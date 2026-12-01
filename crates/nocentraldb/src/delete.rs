//! Deleting a closed database (RFC 0009, "Deleting a database"; NOC-531).

use std::path::{Path, PathBuf};

use crate::error::Error;
use crate::keys::SecretStore;

/// How a database is deleted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Deleting {
    pub(crate) discard_unconfirmed: bool,
    pub(crate) key_file: Option<PathBuf>,
}

/// What gives the keystore the database's keys are in.
pub(crate) type Store<'a> = dyn Fn() -> Result<Box<dyn SecretStore>, keyring_core::Error> + 'a;

pub(crate) fn delete_at(_dir: &Path, _how: &Deleting, _store: &Store<'_>) -> Result<(), Error> {
    Ok(())
}
