//! A stored file on the writing device (RFC 0022, "On a member", "What a
//! member sees before the bytes arrive", "What changes for developers";
//! NOC-853): `space.files().add` seals it into the member's store and
//! returns a [`File`] to set in a write; a read gives it back as plain
//! data, without its key; `open` answers its state at once, `reader` opens
//! its bytes, `info` serves the app's cache, and `db.files().local_size()`
//! counts every local file.

mod support;

use std::io::{Cursor, Read};

use nocentraldb::{
    Db, ErrorCode, File, FileMeta, FileState, InlineFile, ObjectId, OpenOptions, Space, Value,
};
use support::{LOCK, TempDir, now};

/// 1 GiB, the largest stored file.
const LARGEST: u64 = 1 << 30;

/// The test model with `tasks.original`, a stored file, and
/// `projects.scan`, a personal stored file about the project itself.
fn lock() -> String {
    let lock = LOCK
        .replacen(
            r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
            r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
            1,
        )
        .replacen(
            r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" }"#,
            r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" },
        "scan": { "personal": { "person": "self" }, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
            1,
        );
    assert!(lock.contains(r#""original""#) && lock.contains(r#""scan""#));
    lock
}

fn open() -> Db {
    now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap()
}

/// `len` bytes that differ from chunk to chunk.
fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn add(space: &Space, content: &[u8], meta: FileMeta) -> File {
    now(space.files().add(Cursor::new(content.to_vec()), meta)).unwrap()
}

fn original(space: &Space, task: ObjectId) -> Option<File> {
    now(space.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
}

fn read_all(space: &Space, file: &File) -> Vec<u8> {
    let mut read = Vec::new();
    now(space.files().reader(file))
        .unwrap()
        .read_to_end(&mut read)
        .unwrap();
    read
}

#[test]
fn a_stored_file_is_added_written_and_read_back_whole() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    // Three chunks of 64 KiB and a shorter fourth.
    let content = bytes(200_000);
    let file = add(
        &space,
        &content,
        FileMeta::new(200_000)
            .name("whiteboard.jpg")
            .media_type("image/jpeg"),
    );
    assert_eq!(file.size(), 200_000);
    assert_eq!(file.name(), Some("whiteboard.jpg"));
    assert_eq!(file.media_type(), "image/jpeg");
    assert_eq!(file.id().len(), 64, "the file id in lowercase hex");
    assert!(
        file.id()
            .chars()
            .all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    );

    let task = now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];
    let read = original(&space, task).expect("the stored file reads back");
    assert_eq!(read, file);
    assert_eq!(now(space.files().open(&read)).unwrap(), FileState::Here);
    assert_eq!(read_all(&space, &read), content);
}

#[test]
fn a_stored_file_is_attached_to_an_object_that_exists_and_cleared() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let task = now(space.create("tasks", [("title", Value::from("Whiteboard"))]))
        .unwrap()
        .ids[0];
    assert_eq!(original(&space, task), None);

    let content = bytes(70_000);
    let file = add(&space, &content, FileMeta::new(70_000).name("board.png"));
    now(space.update("tasks", task, [("original", Value::from(file.clone()))])).unwrap();
    let read = original(&space, task).expect("the update attaches the file");
    assert_eq!(read, file);
    assert_eq!(read_all(&space, &read), content);

    now(space.update("tasks", task, [("original", Value::clear())])).unwrap();
    assert_eq!(original(&space, task), None);
}

#[test]
fn a_file_without_a_name_or_media_type_reads_no_name_and_octet_stream() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let unnamed = add(&space, b"abc", FileMeta::new(3));
    assert_eq!(unnamed.name(), None);
    assert_eq!(unnamed.media_type(), "application/octet-stream");
    // An empty name is no name: the reference carries no key 5.
    let empty = add(&space, b"abc", FileMeta::new(3).name(""));
    assert_eq!(empty.name(), None);

    let task = now(space.create("tasks", [("original", Value::from(empty))]))
        .unwrap()
        .ids[0];
    assert_eq!(original(&space, task).unwrap().name(), None);
}

#[test]
fn an_empty_file_is_a_stored_file() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, b"", FileMeta::new(0).media_type("text/plain"));
    assert_eq!(file.size(), 0);
    assert_eq!(read_all(&space, &file), Vec::<u8>::new());
}

#[test]
fn a_file_above_1_gib_is_refused_before_a_byte_is_read() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    // A reader that panics when read: the size alone refuses the file.
    struct Unread;
    impl Read for Unread {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("a file above 1 GiB is refused before it is read")
        }
    }
    let refused = now(space.files().add(Unread, FileMeta::new(LARGEST + 1))).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileTooLarge);
    assert_eq!(now(db.files().local_size()).unwrap(), 0);
}

#[test]
fn an_add_that_reads_more_or_fewer_bytes_than_its_size_keeps_nothing() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    for (content, size) in [(bytes(10), 11), (bytes(12), 11)] {
        let refused =
            now(space.files().add(Cursor::new(content), FileMeta::new(size))).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    }
    assert_eq!(now(db.files().local_size()).unwrap(), 0);
}

#[test]
fn a_stored_file_and_an_inline_file_do_not_take_each_others_field() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, b"abc", FileMeta::new(3));
    let inline = InlineFile::new(b"abc".to_vec(), "text/plain").unwrap();

    let refused = now(space.create("tasks", [("title", Value::from(file.clone()))])).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let refused = now(space.create("tasks", [("original", Value::from(inline))])).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
fn info_gives_the_size_whether_it_is_local_and_when_it_was_last_opened() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, &bytes(1_000), FileMeta::new(1_000));
    let info = now(space.files().info(&file)).unwrap();
    assert_eq!(info.size, 1_000);
    assert!(info.local);
    assert_eq!(info.last_opened, None);

    read_all(&space, &file);
    let opened = now(space.files().info(&file)).unwrap().last_opened;
    assert!(
        opened.is_some(),
        "reading the file notes when it was opened"
    );
}

#[test]
fn local_size_counts_the_sealed_bytes_of_every_local_file() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    assert_eq!(now(db.files().local_size()).unwrap(), 0);
    add(&space, &bytes(1_000), FileMeta::new(1_000));
    let one = now(db.files().local_size()).unwrap();
    // A sealed file is padded and carries a header and each chunk's tag.
    assert!(one > 1_000, "{one}");
    let other = now(db.spaces().create()).unwrap();
    add(&other, &bytes(1_000), FileMeta::new(1_000));
    assert_eq!(now(db.files().local_size()).unwrap(), 2 * one);
}

#[test]
fn a_personal_stored_file_is_written_and_read_back() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let content = bytes(5_000);
    let scan = add(&space, &content, FileMeta::new(5_000).name("passport.pdf"));
    let project = now(space.create("projects", [("scan", Value::from(scan.clone()))]))
        .unwrap()
        .ids[0];
    let read = now(space.get("projects", project))
        .unwrap()
        .unwrap()
        .get::<File>("scan")
        .unwrap()
        .expect("the personal stored file reads back");
    assert_eq!(read, scan);
    assert_eq!(read_all(&space, &read), content);
}

#[test]
fn a_file_on_disk_stays_after_the_database_reopens() {
    let dir = TempDir::new("stored-files");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let content = bytes(100_000);
    let (space_id, task) = {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let file = add(&space, &content, FileMeta::new(100_000));
        let task = now(space.create("tasks", [("original", Value::from(file))]))
            .unwrap()
            .ids[0];
        (space.id(), task)
    };
    // Beside the database file, as `<database file>-files`.
    assert!(dir.join("data").join("nocentraldb.sqlite-files").is_dir());
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    let file = original(&space, task).unwrap();
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(read_all(&space, &file), content);
}

#[test]
fn a_file_s_debug_output_shows_neither_its_name_nor_its_key() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let meta = FileMeta::new(3).name("secret-plan.pdf");
    let debug = format!("{meta:?}");
    assert!(!debug.contains("secret-plan"), "{debug}");
    let file = add(&space, b"abc", meta);
    // Only the id and the size: no name, no media type, no key.
    assert_eq!(
        format!("{file:?}"),
        format!("File {{ id: {:?}, size: 3, .. }}", file.id())
    );
}

#[test]
fn a_file_no_write_sets_is_deleted_when_the_database_closes() {
    let dir = TempDir::new("unset-files");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let (space_id, unset, task) = {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let unset = add(
            &space,
            &bytes(3_000),
            FileMeta::new(3_000).name("draft.jpg"),
        );
        let set = add(
            &space,
            &bytes(4_000),
            FileMeta::new(4_000).name("final.jpg"),
        );
        let task = now(space.create("tasks", [("original", Value::from(set))]))
            .unwrap()
            .ids[0];
        // Until the database closes, the app may still set it.
        assert_eq!(now(space.files().open(&unset)).unwrap(), FileState::Here);
        (space.id(), unset, task)
    };
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    assert!(!now(space.files().info(&unset)).unwrap().local);
    let set = original(&space, task).unwrap();
    assert_eq!(now(space.files().open(&set)).unwrap(), FileState::Here);
    let one = now(space.files().info(&set)).unwrap();
    assert!(one.local);
    assert_eq!(
        dir.join("data")
            .join("nocentraldb.sqlite-files")
            .join(space_id.to_string())
            .read_dir()
            .unwrap()
            .count(),
        1,
        "only the file a write set stays on disk"
    );
}

#[test]
fn reading_a_file_that_is_not_local_or_does_not_open_is_refused() {
    let dir = TempDir::new("unreadable-files");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let (space_id, unset, task) = {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let unset = add(&space, &bytes(3_000), FileMeta::new(3_000));
        let set = add(&space, &bytes(3_000), FileMeta::new(3_000));
        let task = now(space.create("tasks", [("original", Value::from(set))]))
            .unwrap()
            .ids[0];
        (space.id(), unset, task)
    };
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    let refused = now(space.files().reader(&unset)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileNotLocal);

    // One byte of the sealed file flipped on disk.
    let set = original(&space, task).unwrap();
    let path = dir
        .join("data")
        .join("nocentraldb.sqlite-files")
        .join(space_id.to_string())
        .join(set.id());
    let mut sealed = std::fs::read(&path).unwrap();
    let middle = sealed.len() / 2;
    sealed[middle] ^= 1;
    std::fs::write(&path, sealed).unwrap();
    let refused = now(space.files().reader(&set)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileDamaged);
}

#[test]
fn a_file_of_another_space_is_refused() {
    let db = open();
    let here = now(db.spaces().create()).unwrap();
    let there = now(db.spaces().create()).unwrap();
    let added = add(&here, &bytes(2_000), FileMeta::new(2_000));
    let task = now(here.create("tasks", [("original", Value::from(added.clone()))]))
        .unwrap()
        .ids[0];
    let read = original(&here, task).unwrap();

    // Neither the file `add` returned nor the one a read gave is set into
    // another space: the app moves the object or adds the file there.
    for file in [added, read.clone()] {
        let refused = now(there.create("tasks", [("original", Value::from(file))])).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    }

    // In its own space a file read back is set again, into another object.
    let other = now(here.create("tasks", [("original", Value::from(read.clone()))]))
        .unwrap()
        .ids[0];
    assert_eq!(original(&here, other), Some(read));
}

#[test]
fn a_file_another_handle_set_stays_when_one_handle_closes() {
    let dir = TempDir::new("two-handles");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let (space_id, set, unset) = {
        let first = now(Db::open(options())).unwrap();
        let space = now(first.spaces().create()).unwrap();
        let set = add(&space, &bytes(3_000), FileMeta::new(3_000));
        let unset = add(&space, &bytes(4_000), FileMeta::new(4_000));
        {
            let second = now(Db::open(options())).unwrap();
            let theirs = now(second.spaces().get(space.id())).unwrap();
            // The second handle sets the file the first one added.
            now(theirs.create("tasks", [("original", Value::from(set.clone()))])).unwrap();
        }
        (space.id(), set, unset)
    };
    let again = now(Db::open(options())).unwrap();
    let space = now(again.spaces().get(space_id)).unwrap();
    assert_eq!(now(space.files().open(&set)).unwrap(), FileState::Here);
    assert!(!now(space.files().info(&unset)).unwrap().local);
}

#[test]
fn a_second_handle_closing_keeps_the_files_the_first_one_adds() {
    let dir = TempDir::new("two-handles-adding");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let first = now(Db::open(options())).unwrap();
    let space = now(first.spaces().create()).unwrap();
    let pending = add(&space, &bytes(3_000), FileMeta::new(3_000));
    drop(now(Db::open(options())).unwrap());
    // The first handle may still set it.
    assert_eq!(now(space.files().open(&pending)).unwrap(), FileState::Here);
    now(space.create("tasks", [("original", Value::from(pending.clone()))])).unwrap();
    assert_eq!(now(space.files().open(&pending)).unwrap(), FileState::Here);
}

#[test]
fn after_a_crash_a_file_still_unset_goes_and_one_marked_set_stays() {
    let dir = TempDir::new("crash");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let (space_id, left, kept) = {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let left = add(&space, &bytes(3_000), FileMeta::new(3_000));
        let kept = add(&space, &bytes(4_000), FileMeta::new(4_000));
        now(space.create("tasks", [("original", Value::from(left.clone()))])).unwrap();
        now(space.create("tasks", [("original", Value::from(kept.clone()))])).unwrap();
        (space.id(), left, kept)
    };
    // What a crash between an add and the write that sets it leaves: the
    // file, its row still marked unset. A write marks its files set before
    // its fold, so a crash during the fold leaves them marked set.
    rusqlite::Connection::open(dir.join("data").join("nocentraldb.sqlite"))
        .unwrap()
        .execute(
            "UPDATE stored_files SET unset = 1 WHERE sealed_size < ?1",
            [kept.size() as i64],
        )
        .unwrap();
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    assert!(!now(space.files().info(&left)).unwrap().local);
    assert!(now(space.files().info(&kept)).unwrap().local);
}

#[test]
fn an_object_that_holds_a_stored_file_moves_only_with_a_relay_and_is_not_copied_yet() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let other = now(db.spaces().create()).unwrap();
    let file = add(&space, &bytes(2_000), FileMeta::new(2_000));
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    let read = now(space.get("tasks", task)).unwrap().unwrap();

    // The relay copies the file first: a database without one cannot.
    let refused = now(space.move_objects(std::slice::from_ref(&read), &other)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    let after = now(space.get("tasks", task)).unwrap().unwrap();
    assert_eq!(after.moved_to(), None, "nothing was written");

    let copy = nocentraldb::AdHoc {
        copy: vec![read],
        ..nocentraldb::AdHoc::default()
    };
    let refused = now(db.spaces().create_ad_hoc(copy)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
}

#[test]
fn an_add_whose_reader_fails_keeps_nothing_on_disk() {
    let dir = TempDir::new("failing-reader");
    let db = now(Db::open(
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key")),
    ))
    .unwrap();
    let space = now(db.spaces().create()).unwrap();
    /// Gives 100 KiB, then fails.
    struct Failing(usize);
    impl Read for Failing {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0 >= 100 * 1024 {
                return Err(std::io::Error::other("the disk went away"));
            }
            let n = buf.len().min(100 * 1024 - self.0);
            buf[..n].fill(7);
            self.0 += n;
            Ok(n)
        }
    }
    let refused = now(space.files().add(Failing(0), FileMeta::new(1_000_000))).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    assert_eq!(now(db.files().local_size()).unwrap(), 0);
    let held = dir
        .join("data")
        .join("nocentraldb.sqlite-files")
        .join(space.id().to_string());
    let left = std::fs::read_dir(&held).map_or(0, |entries| entries.count());
    assert_eq!(left, 0, "no part of the file is left");
}

#[test]
fn a_second_handle_under_another_spelling_of_the_path_keeps_the_first_one_s_adds() {
    let dir = TempDir::new("two-spellings");
    std::fs::create_dir_all(dir.join("other")).unwrap();
    let first = now(Db::open(
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key")),
    ))
    .unwrap();
    let space = now(first.spaces().create()).unwrap();
    let pending = add(&space, &bytes(3_000), FileMeta::new(3_000));
    // The same directory, spelled through another one.
    let again = dir.join("other").join("..").join("data");
    drop(
        now(Db::open(
            OpenOptions::new(&lock())
                .path(again)
                .key_file(dir.join("member.key")),
        ))
        .unwrap(),
    );
    assert_eq!(now(space.files().open(&pending)).unwrap(), FileState::Here);
    now(space.create("tasks", [("original", Value::from(pending.clone()))])).unwrap();
    assert_eq!(now(space.files().open(&pending)).unwrap(), FileState::Here);
}

#[test]
fn a_file_one_handle_added_stays_for_another_handle_after_the_first_closes() {
    let dir = TempDir::new("last-handle");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let first = now(Db::open(options())).unwrap();
    let space_id = now(first.spaces().create()).unwrap().id();
    let second = now(Db::open(options())).unwrap();
    let file = {
        let space = now(first.spaces().get(space_id)).unwrap();
        add(&space, &bytes(3_000), FileMeta::new(3_000))
    };
    drop(first);
    // The first handle closed; the second one sets the file it added.
    let space = now(second.spaces().get(space_id)).unwrap();
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();
    drop((space, second));
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
}

#[test]
fn a_process_that_does_not_get_the_store_s_lock_cleans_nothing_up() {
    let dir = TempDir::new("other-process");
    let options = || {
        OpenOptions::new(&lock())
            .path(dir.join("data"))
            .key_file(dir.join("member.key"))
    };
    let (space_id, left) = {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let left = add(&space, &bytes(3_000), FileMeta::new(3_000));
        now(space.create("tasks", [("original", Value::from(left.clone()))])).unwrap();
        (space.id(), left)
    };
    rusqlite::Connection::open(dir.join("data").join("nocentraldb.sqlite"))
        .unwrap()
        .execute_batch("UPDATE stored_files SET unset = 1")
        .unwrap();
    // Another process holds the database open: it holds the store's lock.
    let other =
        std::fs::File::create(dir.join("data").join("nocentraldb.sqlite-files.lock")).unwrap();
    other.lock_shared().unwrap();
    {
        let db = now(Db::open(options())).unwrap();
        let space = now(db.spaces().get(space_id)).unwrap();
        assert!(
            now(space.files().info(&left)).unwrap().local,
            "a file another process may still set stays"
        );
    }
    other.unlock().unwrap();
    let db = now(Db::open(options())).unwrap();
    let space = now(db.spaces().get(space_id)).unwrap();
    assert!(!now(space.files().info(&left)).unwrap().local);
}

#[test]
fn a_file_of_another_space_is_refused_by_open_reader_and_info() {
    let db = open();
    let here = now(db.spaces().create()).unwrap();
    let there = now(db.spaces().create()).unwrap();
    let file = add(&here, &bytes(2_000), FileMeta::new(2_000));
    let refused = now(there.files().open(&file)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    let refused = now(there.files().reader(&file)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
    let refused = now(there.files().info(&file)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue, "{refused}");
}

#[test]
fn deleting_a_database_deletes_its_stored_files() {
    let dir = TempDir::new("delete-with-files");
    let data = dir.join("data");
    let key_file = dir.join("member.key");
    {
        let db = now(Db::open(
            OpenOptions::new(&lock()).path(&data).key_file(&key_file),
        ))
        .unwrap();
        let space = now(db.spaces().create()).unwrap();
        let file = add(&space, &bytes(3_000), FileMeta::new(3_000));
        now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    }
    assert!(data.join("nocentraldb.sqlite-files").is_dir());
    now(nocentraldb::delete_database_with(
        &data,
        nocentraldb::DeleteDatabase {
            key_file: Some(key_file.clone()),
            ..nocentraldb::DeleteDatabase::default()
        },
    ))
    .unwrap();
    assert!(
        !data.exists(),
        "the store and its lock go with the database"
    );
}
