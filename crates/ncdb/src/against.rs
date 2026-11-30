//! `ncdb model check --against <base lock> [<new lock>]` (NOC-704; Carsten,
//! 2026-11-30, A): passes exactly when the new lock is an additive change
//! of the base lock. It reads no schema, so a CI step can hold a pull
//! request's lock against the base branch's whatever the schema says.
//!
//! The rule is the core's `check::successor`, the one `ncdb model build`
//! applies against the previous lock and the SDK applies on the device
//! against the lock it last opened the database with.

use std::path::Path;

use ncdb_core::model_lock::{ModelLock, check};

use crate::Outcome;
use crate::host::Host;
use crate::model::{parse, read};
use crate::report;
use crate::texts;

/// Checks the lock at `new` against the lock at `base`.
pub fn run(host: &mut dyn Host, base: &Path, new: &Path) -> Outcome {
    match compare(host, base, new) {
        Ok(message) => Outcome::out(0, message),
        Err(message) => Outcome::err(1, message),
    }
}

fn compare(host: &mut dyn Host, base: &Path, new: &Path) -> Result<String, String> {
    let base_name = base.display().to_string();
    let new_name = new.display().to_string();
    let base = load(host, base, &base_name, |n| texts::against_missing(n))?;
    let new = load(host, new, &new_name, |n| texts::lock_missing(n))?;
    let refusals = check::successor(&base, &new);
    if !refusals.is_empty() {
        return Err(report::refused(&new_name, Some(&base), &refusals));
    }
    let (from, to) = (base.model.version, new.model.version);
    let mut out = String::new();
    if base != new {
        out = format!("{new_name}: {}", report::changes(Some(&base), &new));
    }
    if from == to {
        out.push_str(&format!("{}\n", texts::additive(from, to)));
    }
    Ok(out)
}

/// The lock at `path`, which must be one `ncdb model build` wrote, or the
/// message that refuses it.
fn load(
    host: &mut dyn Host,
    path: &Path,
    name: &str,
    missing: fn(&str) -> String,
) -> Result<ModelLock, String> {
    let text = read(host, path).map_err(|message| format!("{name}: {message}\n"))?;
    let Some(text) = text else {
        return Err(format!("{}\n", missing(name)));
    };
    parse(&text).map_err(|message| format!("{name}: {message}\n"))
}
