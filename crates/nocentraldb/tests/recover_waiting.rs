//! A recovery code on a database that waits to be paired (RFC 0010, "The
//! recovery code"; Carsten, 2026-11-30, NOC-710): the open drops the member
//! key the database drew for the pairing, recovers the account onto that
//! database and reads `recovered`. A database that holds an account still
//! refuses the code (NOC-267), and a pairing answer that arrives later for
//! the dropped member key fails and changes nothing.

mod support;

use nocentraldb::{AccountOrigin, Db, ErrorCode, NoticeCode, OpenOptions, PairKind};
use support::{LOCK, TempDir, now};

/// A database at `dir` with its keys in a key file there.
fn at(dir: &TempDir, name: &str) -> OpenOptions {
    OpenOptions::new(LOCK)
        .path(dir.join(name))
        .key_file(dir.join(&format!("{name}.keys")))
}

fn open(options: OpenOptions) -> Db {
    now(Db::open(options)).unwrap()
}

/// The words of `db`'s recovery code, joined as the person types them.
fn words(db: &Db) -> String {
    now(db.account().recovery_code())
        .unwrap()
        .expect("a new account has its code")
        .words()
        .join(" ")
}

#[test]
fn a_database_waiting_to_be_paired_recovers_the_account_with_a_new_member_key() {
    let dir = TempDir::new("recover-waiting");
    let laptop = open(at(&dir, "laptop"));
    let words = words(&laptop);
    let waiting = open(at(&dir, "phone").pairing());
    let drawn = waiting.member();
    assert_eq!(waiting.account().origin(), None);
    drop(waiting);

    let phone = open(at(&dir, "phone").recover(&words));

    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    assert_eq!(phone.account().identity(), laptop.account().identity());
    assert_ne!(
        phone.member(),
        drawn,
        "the member key drawn for the pairing is dropped"
    );
    let notice = now(phone.account().recovered()).unwrap();
    assert_eq!(
        notice.map(|notice| notice.code),
        Some(NoticeCode::AccountRecovered)
    );
    // It holds the account key: it creates a space, which a database
    // waiting to be paired cannot.
    now(phone.spaces().create()).unwrap();
    let member = phone.member();
    drop(phone);

    let phone = open(at(&dir, "phone"));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    assert_eq!(phone.member(), member, "the recovered keys are kept");
    assert_eq!(phone.account().identity(), laptop.account().identity());
    assert_eq!(now(phone.account().recovered()).unwrap(), None);
}

#[test]
fn a_pairing_answer_for_the_dropped_member_key_fails_and_changes_nothing() {
    let dir = TempDir::new("recover-waiting-answer");
    let laptop = open(at(&dir, "laptop"));
    let words = words(&laptop);
    let waiting = open(at(&dir, "phone").pairing());
    let invitation = now(waiting.invitation());
    drop(waiting);
    let paired = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    let phone = open(at(&dir, "phone").recover(&words));
    let member = phone.member();

    let refused = now(phone.account().complete_pairing(&paired.answer)).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidCertificate);
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    assert_eq!(phone.member(), member);
    drop(phone);
    let phone = open(at(&dir, "phone"));
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Recovered));
    assert_eq!(phone.member(), member);
    assert_eq!(phone.account().identity(), laptop.account().identity());
}

#[test]
fn words_that_are_no_recovery_code_leave_the_waiting_database_as_it_was() {
    let dir = TempDir::new("recover-waiting-bad");
    let waiting = open(at(&dir, "phone").pairing());
    let drawn = waiting.member();
    drop(waiting);

    let refused = now(Db::open(at(&dir, "phone").recover("abandon abandon"))).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let waiting = open(at(&dir, "phone").pairing());
    assert_eq!(waiting.member(), drawn);
    assert_eq!(waiting.account().origin(), None);
    assert_eq!(waiting.account().identity(), None);
}

#[test]
fn a_database_that_holds_an_account_still_refuses_the_recovery_code() {
    let dir = TempDir::new("recover-holds-account");
    let laptop = open(at(&dir, "laptop"));
    let words = words(&laptop);
    // A paired device holds the account.
    let phone = open(at(&dir, "phone").pairing());
    let paired = now(laptop
        .account()
        .pair(PairKind::Device, &now(phone.invitation())))
    .unwrap();
    now(phone.account().complete_pairing(&paired.answer)).unwrap();
    let member = phone.member();
    drop(phone);

    let refused = now(Db::open(at(&dir, "phone").recover(&words))).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    let phone = open(at(&dir, "phone"));
    assert_eq!(phone.member(), member);
    assert_eq!(phone.account().origin(), Some(AccountOrigin::Paired));
}

/// The open that may replace a key record awaits it without holding the
/// keystore, so its future stays `Send`, as the Tauri plugin needs it.
/// In the browser no future is `Send`.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn opening_is_send() {
    fn send<T: Send>(_: &T) {}
    let open = Db::open(OpenOptions::new(LOCK).in_memory());
    send(&open);
}
