//! `keychain_probe`: opens or deletes the database in one directory with
//! the platform keystore, and prints the outcome: `ok`, or the error's code,
//! such as `KeyStoreAccessDenied`. The macOS workflow
//! (.github/workflows/macos-keychain.yml, scripts/macos-keychain.sh) signs
//! copies of it with different identities and checks which copy the
//! keychain admits to an entry another copy wrote (RFC 0003, "The member
//! key"; NOC-988). An example of the SDK, not part of it; it uses only the
//! SDK's public API.
//!
//! ```text
//! cargo run -p nocentraldb --example keychain_probe -- open <dir>
//! cargo run -p nocentraldb --example keychain_probe -- delete <dir>
//! ```
//!
//! On macOS it turns off the keychain's prompts for its own process, so a
//! build the keychain does not admit fails at once, as it does where no
//! prompt can be shown, instead of waiting for a person. `NCDB_PROBE_BUILD`,
//! read when it is built, goes into the binary, so two builds differ.

use nocentraldb::{Db, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, verb, dir] = args.as_slice() else {
        eprintln!("usage: keychain_probe open|delete <dir>");
        std::process::exit(2);
    };
    #[cfg(target_os = "macos")]
    let _no_prompts =
        security_framework::os::macos::keychain::SecKeychain::disable_user_interaction()
            .expect("the keychain's prompts can be turned off");
    let outcome = match verb.as_str() {
        "open" => now(Db::open(OpenOptions::new(LOCK).path(dir))).map(drop),
        "delete" => now(nocentraldb::delete_database_with(
            dir,
            nocentraldb::DeleteDatabase {
                discard_unconfirmed: true,
                ..Default::default()
            },
        )),
        _ => {
            eprintln!("usage: keychain_probe open|delete <dir>");
            std::process::exit(2);
        }
    };
    eprintln!(
        "build {}",
        option_env!("NCDB_PROBE_BUILD").unwrap_or("plain")
    );
    match outcome {
        Ok(()) => println!("ok"),
        Err(error) => {
            eprintln!("{error}");
            println!("{:?}", error.code());
        }
    }
}

/// The outcome of `future`, which a native open or delete never waits in.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("a native open or delete never waits"),
    }
}
