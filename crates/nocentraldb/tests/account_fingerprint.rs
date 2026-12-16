//! `db.account().fingerprint()` and `fingerprint_words_match` (RFC 0009,
//! "Accounts and devices"; RFC 0019, "R2. The fingerprint as words";
//! NOC-994): the fingerprint of this database's own account, the one
//! `members().list()` gives for its own member, the same on every device
//! of the account, and a check of chosen words against it.

mod support;

use nocentraldb::{Db, ErrorCode, Fingerprint, OpenOptions, PairKind, PairingAnswer};
use support::{LOCK, TempDir, now};

fn at(dir: &TempDir, name: &str) -> OpenOptions {
    OpenOptions::new(LOCK)
        .path(dir.join(name))
        .key_file(dir.join(&format!("{name}.keys")))
}

fn open(options: OpenOptions) -> Db {
    now(Db::open(options)).unwrap()
}

fn pair(device: &Db, new: &Db) {
    let invitation = now(new.invitation()).to_string().parse().unwrap();
    let paired = now(device.account().pair(PairKind::Device, &invitation)).unwrap();
    let answer: PairingAnswer = paired.answer.to_string().parse().unwrap();
    now(new.account().complete_pairing(&answer)).unwrap();
}

/// The fingerprint `db` lists itself with in a space it creates.
fn own_account(db: &Db) -> Fingerprint {
    let space = now(db.spaces().create()).unwrap();
    now(space.members().list())
        .unwrap()
        .into_iter()
        .find(|member| member.is_self)
        .expect("the database is a member of its own space")
        .account
}

#[test]
fn the_fingerprint_is_the_one_the_members_list_gives_for_this_database() {
    let dir = TempDir::new("fingerprint-own");
    let laptop = open(at(&dir, "laptop"));
    let fingerprint = laptop.account().fingerprint().expect("an account");
    assert_eq!(fingerprint, own_account(&laptop));
    assert_eq!(fingerprint.words().len(), 32);
}

#[test]
fn every_device_of_the_account_gives_the_same_fingerprint() {
    let dir = TempDir::new("fingerprint-paired");
    let laptop = open(at(&dir, "laptop"));
    let phone = open(at(&dir, "phone").pairing());
    assert_eq!(phone.account().fingerprint(), None);
    pair(&laptop, &phone);
    let fingerprint = phone.account().fingerprint().expect("paired");
    assert_eq!(Some(fingerprint), laptop.account().fingerprint());
    assert_eq!(
        fingerprint.to_string(),
        laptop.account().fingerprint().unwrap().to_string()
    );
    assert_eq!(fingerprint, own_account(&phone));
}

#[test]
fn words_at_their_positions_match_in_any_letter_case() {
    let dir = TempDir::new("fingerprint-match");
    let laptop = open(at(&dir, "laptop"));
    let words = laptop.account().fingerprint().unwrap().words();
    let upper = words[31].to_uppercase();
    let padded = format!("  {}  ", words[9].to_lowercase());
    let chosen = [(1, words[0]), (10, padded.as_str()), (32, upper.as_str())];
    assert_eq!(laptop.account().fingerprint_words_match(&chosen), Ok(true));
}

#[test]
fn a_word_at_another_position_does_not_match() {
    let dir = TempDir::new("fingerprint-mismatch");
    let laptop = open(at(&dir, "laptop"));
    let words = laptop.account().fingerprint().unwrap().words();
    // The word lists of even and odd offsets share no word, so the word of
    // position 2 never stands at position 1.
    let chosen = [(1, words[1]), (3, words[2]), (5, words[4])];
    assert_eq!(laptop.account().fingerprint_words_match(&chosen), Ok(false));
}

#[test]
fn another_accounts_words_do_not_match() {
    let dir = TempDir::new("fingerprint-other");
    let laptop = open(at(&dir, "laptop"));
    let other = open(at(&dir, "other"));
    let words = other.account().fingerprint().unwrap().words();
    let chosen: Vec<(usize, &str)> = (1..=32).map(|p| (p, words[p - 1])).collect();
    assert_eq!(laptop.account().fingerprint_words_match(&chosen), Ok(false));
}

#[test]
fn a_database_waiting_to_be_paired_matches_no_words() {
    let dir = TempDir::new("fingerprint-waiting");
    let laptop = open(at(&dir, "laptop"));
    let phone = open(at(&dir, "phone").pairing());
    let words = laptop.account().fingerprint().unwrap().words();
    let chosen = [(1, words[0]), (2, words[1]), (3, words[2])];
    assert_eq!(phone.account().fingerprint_words_match(&chosen), Ok(false));
}

#[test]
fn a_position_outside_the_fingerprint_is_an_invalid_value() {
    let dir = TempDir::new("fingerprint-invalid");
    let laptop = open(at(&dir, "laptop"));
    let words = laptop.account().fingerprint().unwrap().words();
    for chosen in [
        [(0, words[0]), (2, words[1]), (3, words[2])],
        [(1, words[0]), (2, words[1]), (33, words[0])],
    ] {
        let refused = laptop
            .account()
            .fingerprint_words_match(&chosen)
            .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue);
    }
}

#[test]
fn fewer_than_three_words_or_a_position_twice_is_an_invalid_value() {
    let dir = TempDir::new("fingerprint-too-few");
    let laptop = open(at(&dir, "laptop"));
    let words = laptop.account().fingerprint().unwrap().words();
    for chosen in [
        vec![],
        vec![(1, words[0])],
        vec![(1, words[0]), (2, words[1])],
        vec![(1, words[0]), (2, words[1]), (1, words[0])],
    ] {
        let refused = laptop
            .account()
            .fingerprint_words_match(&chosen)
            .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{chosen:?}");
    }
}
