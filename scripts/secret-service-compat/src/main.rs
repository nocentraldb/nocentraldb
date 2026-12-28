//! The entry of a database in the Secret Service, written and read through
//! zbus-secret-service-keyring-store 1.0.1 as nocentraldb up to 0.8 did
//! (NOC-408).
//!
//! - `secret-service-compat write <user> <hex>` keeps the bytes `<hex>` as
//!   the entry of `<user>`;
//! - `secret-service-compat read <user>` prints the entry of `<user>` in
//!   hex, or `none` when there is none.

use std::process::ExitCode;
use std::sync::Arc;

use keyring_core::{CredentialStore, Error};

/// The service of every entry the SDK writes, as in
/// crates/nocentraldb/src/keys/store.rs.
const SERVICE: &str = "nocentraldb";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("secret-service-compat: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result<(), String> {
    // As the SDK held it: the store behind keyring-core's `CredentialStore`.
    let store: Arc<CredentialStore> =
        zbus_secret_service_keyring_store::Store::new().map_err(|e| e.to_string())?;
    match args {
        ["write", user, hex] => {
            let entry = store
                .build(SERVICE, user, None)
                .map_err(|e| e.to_string())?;
            entry.set_secret(&decode(hex)?).map_err(|e| e.to_string())
        }
        ["read", user] => {
            let entry = store
                .build(SERVICE, user, None)
                .map_err(|e| e.to_string())?;
            match entry.get_secret() {
                Ok(secret) => {
                    println!("{}", encode(&secret));
                    Ok(())
                }
                Err(Error::NoEntry) => {
                    println!("none");
                    Ok(())
                }
                Err(error) => Err(error.to_string()),
            }
        }
        _ => Err("usage: write <user> <hex> | read <user>".to_string()),
    }
}

fn encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode(hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() % 2 != 0 {
        return Err("odd number of hex digits".to_string());
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}
