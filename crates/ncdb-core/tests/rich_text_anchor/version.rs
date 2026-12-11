//! The read version and its cache (RFC 0013, "An agent: anchored edits",
//! "The version"): the document's state at the read, held in a
//! device-local cache with a time limit. An edit that names a version the
//! cache no longer holds is refused, and the agent reads again.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::anchor::{Error, Version, Versions};

use crate::doc::{p, t};
use crate::support::{Field, LIMIT, NONE, NOW, key, lease, replace};

fn field() -> Field {
    Field::new(vec![p(vec![t("We ship on Friday.")])])
}

#[test]
fn a_read_gives_the_markdown_and_a_version() {
    let field = field();
    let mut versions = Versions::new(LIMIT);
    let one = versions.read(key(), &field.state, NOW);
    let two = versions.read(key(), &field.state, NOW);
    assert_eq!(one.markdown, "We ship on Friday.");
    assert_ne!(one.version, two.version);
    let printed = format!("{one:?}");
    assert!(!printed.contains("Friday"), "{printed}");
}

#[test]
fn a_version_is_held_until_its_time_limit_passes_after_its_last_use() {
    let mut field = field();
    let mut versions = Versions::new(LIMIT);
    let reading = versions.read(key(), &field.state, NOW);
    let mut lease = lease();
    let written = versions
        .edit(
            &reading.version,
            &mut lease,
            &NONE,
            &[replace("Friday", "Monday")],
            NOW + LIMIT - 1,
        )
        .unwrap();
    field.agent(&written);
    // The edit used the version: it is held for the limit from then on
    // (Carsten, 2026-11-27, NOC-566), past the limit after the read.
    let written = versions
        .edit(
            &reading.version,
            &mut lease,
            &NONE,
            &[replace("Monday", "Tuesday")],
            NOW + 2 * LIMIT - 2,
        )
        .unwrap();
    field.agent(&written);
    assert_eq!(
        versions.edit(
            &reading.version,
            &mut lease,
            &NONE,
            &[replace("Tuesday", "Wednesday")],
            NOW + 3 * LIMIT - 2
        ),
        Err(Error::VersionUnknown)
    );
}

#[test]
fn a_refused_edit_does_not_hold_the_version_longer() {
    let field = field();
    let mut versions = Versions::new(LIMIT);
    let reading = versions.read(key(), &field.state, NOW);
    let mut lease = lease();
    assert_eq!(
        versions.edit(
            &reading.version,
            &mut lease,
            &NONE,
            &[replace("Saturday", "Sunday")],
            NOW + LIMIT - 1,
        ),
        Err(Error::AnchorNotFound { edit: 0 })
    );
    assert_eq!(
        versions.edit(
            &reading.version,
            &mut lease,
            &NONE,
            &[replace("Friday", "Monday")],
            NOW + LIMIT
        ),
        Err(Error::VersionUnknown)
    );
}

#[test]
fn a_version_the_cache_never_held_is_unknown() {
    let mut versions = Versions::new(LIMIT);
    assert_eq!(
        versions.edit(
            &Version([1; 16]),
            &mut lease(),
            &NONE,
            &[replace("a", "b")],
            NOW
        ),
        Err(Error::VersionUnknown)
    );
}
