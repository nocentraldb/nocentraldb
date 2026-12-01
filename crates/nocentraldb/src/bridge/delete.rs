//! `deleteDatabase` (RFC 0009, "Deleting a database"; NOC-531): deletes a
//! closed database by its name, before or without an `open`. In the
//! browser, the worker's database on OPFS with its keys in IndexedDB; in a
//! native host, such as the Tauri plugin, the database under the host's
//! directory with its keystore entry or key file.

use ncdb_core::cbor::Value;

use super::{Bridge, Failed, get, invalid, text};

/// Deletes the database `name`, discarding changes no relay confirmed
/// only when `discardUnconfirmed` is true.
pub(super) async fn delete(bridge: &Bridge, args: &Value) -> Result<Value, Failed> {
    let name = text(args, "name")
        .map_err(|_| invalid(crate::texts::bridge::DELETE_TAKES_ANAME))?;
    let discard = matches!(get(args, "discardUnconfirmed"), Some(Value::Bool(true)));
    #[cfg(target_arch = "wasm32")]
    {
        let _ = bridge;
        crate::browser::delete(name, discard).await?;
    }
    #[cfg(not(target_arch = "wasm32"))]
    match &bridge.home {
        Some(home) => home.databases.delete(name, discard).await?,
        None => return Err(invalid(crate::texts::bridge::DELETE_TAKES_ANAME)),
    }
    Ok(Value::Null)
}
