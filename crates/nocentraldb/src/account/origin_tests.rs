//! `Account::origin()` (RFC 0009, "Accounts and devices"; RFC 0010, "The
//! account space"; Carsten, 2026-11-29, NOC-586): whether this database
//! created its account, paired into it, or recovered it, kept beside the
//! log so that a reopen reads the same. A database at a path needs a file
//! system and a key file, which the browser's database does not have.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::AccountOrigin;
use crate::db::{Db, OpenOptions, lock};
use crate::members::tests::now;
use crate::pairing::PairKind;

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// A directory of its own, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ncdb-origin-{}-{n}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&dir.0);
        dir
    }

    /// The options of the database `name` in this directory, with its key
    /// file there.
    fn options(&self, name: &str) -> OpenOptions {
        OpenOptions::new(LOCK)
            .path(self.0.join(name))
            .key_file(self.0.join(format!("{name}.keys")))
    }

    fn open(&self, options: OpenOptions) -> Db {
        now(Db::open(options)).expect("the database opens")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Pairs the database `name`, opened for pairing, as `kind` with `with`.
fn pair(dir: &Dir, name: &str, kind: PairKind, with: &Db) -> Db {
    let options = dir.options(name).pairing();
    let options = match kind {
        PairKind::Agent => options.agent(),
        PairKind::Device => options,
    };
    let new = dir.open(options);
    let invitation = now(new.invitation());
    let paired = now(with.account().pair(kind, &invitation)).unwrap();
    now(new.account().complete_pairing(&paired.answer)).unwrap();
    new
}

#[test]
fn a_database_that_draws_its_account_was_created_and_stays_so_after_a_reopen() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    assert_eq!(laptop.account().origin(), Some(AccountOrigin::Created));
    drop(laptop);

    let laptop = dir.open(dir.options("laptop"));
    assert_eq!(laptop.account().origin(), Some(AccountOrigin::Created));
}

#[test]
fn an_agent_that_draws_its_account_was_created() {
    let dir = Dir::new();
    let agent = dir.open(dir.options("agent").agent());
    assert_eq!(agent.account().origin(), Some(AccountOrigin::Created));
}

#[test]
fn a_paired_device_was_paired_and_stays_so_after_a_reopen() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    let phone = pair(&dir, "phone", PairKind::Device, &laptop);
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Paired));
    drop(phone);

    let phone = dir.open(dir.options("phone"));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Paired));
    // The device that paired it still created its account.
    assert_eq!(laptop.account().origin(), Some(AccountOrigin::Created));
}

#[test]
fn a_paired_agent_was_paired_and_stays_so_after_a_reopen() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    let agent = pair(&dir, "agent", PairKind::Agent, &laptop);
    assert_eq!(agent.account().origin(), Some(AccountOrigin::Paired));
    drop(agent);

    let agent = dir.open(dir.options("agent").agent());
    assert_eq!(agent.account().origin(), Some(AccountOrigin::Paired));
}

#[test]
fn a_recovered_device_was_recovered_and_stays_so_after_a_reopen() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    let words = now(laptop.account().recovery_code())
        .unwrap()
        .expect("a new account has its code")
        .words()
        .join(" ");
    drop(laptop);

    let phone = dir.open(dir.options("phone").recover(&words));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    drop(phone);

    let phone = dir.open(dir.options("phone"));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
}

/// A database with an account of its own that pairs links its account
/// into the person's, and reads `paired` from then on (NOC-682 Q2).
#[test]
fn a_linked_database_reads_paired_and_stays_so_after_a_reopen() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    let tablet = dir.open(dir.options("tablet"));
    now(tablet.spaces().create()).unwrap();
    assert_eq!(tablet.account().origin(), Some(AccountOrigin::Created));

    let invitation = now(tablet.invitation());
    let paired = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    now(tablet.account().complete_pairing(&paired.answer)).unwrap();
    assert_eq!(tablet.account().origin(), Some(AccountOrigin::Paired));
    drop(tablet);

    let tablet = dir.open(dir.options("tablet"));
    assert_eq!(tablet.account().origin(), Some(AccountOrigin::Paired));
}

/// Makes `db` a database from before the note (NOC-682 Q1): it keeps no
/// origin.
fn forget_origin(db: Db) {
    lock(&db.inner).view.clear_origin().unwrap();
}

#[test]
fn an_old_database_that_drew_its_account_reads_created_and_keeps_it() {
    let dir = Dir::new();
    forget_origin(dir.open(dir.options("laptop")));

    let laptop = dir.open(dir.options("laptop"));
    assert_eq!(laptop.account().origin(), Some(AccountOrigin::Created));
    assert_eq!(
        lock(&laptop.inner).view.origin().unwrap(),
        Some(ncdb_core::view::Origin::Created),
        "worked out once, and written"
    );
}

#[test]
fn an_old_paired_device_that_keeps_its_joined_row_reads_paired_and_keeps_it() {
    let dir = Dir::new();
    let laptop = dir.open(dir.options("laptop"));
    let phone = pair(&dir, "phone", PairKind::Device, &laptop);
    assert!(lock(&phone.inner).view.joined().unwrap());
    forget_origin(phone);

    let phone = dir.open(dir.options("phone"));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Paired));
    assert_eq!(
        lock(&phone.inner).view.origin().unwrap(),
        Some(ncdb_core::view::Origin::Paired),
        "worked out once, and written"
    );
}

#[test]
fn an_old_database_that_waits_to_be_paired_keeps_no_origin() {
    let dir = Dir::new();
    forget_origin(dir.open(dir.options("phone").pairing()));

    let phone = dir.open(dir.options("phone").pairing());
    assert_eq!(phone.account().origin(), None);
    assert_eq!(lock(&phone.inner).view.origin().unwrap(), None);
}

#[test]
fn the_names_are_those_of_the_typescript_sdk() {
    assert_eq!(AccountOrigin::Created.as_str(), "created");
    assert_eq!(AccountOrigin::Paired.as_str(), "paired");
    assert_eq!(AccountOrigin::Recovered.as_str(), "recovered");
}
