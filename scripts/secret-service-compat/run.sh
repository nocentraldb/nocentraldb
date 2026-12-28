#!/usr/bin/env bash
# NOC-408: the device's entry in the Secret Service across the move of the
# Linux keystore. Builds the earlier store (this folder's program), then runs,
# in a D-Bus session of its own with gnome-keyring unlocked, the ignored
# tests of crates/nocentraldb that need it, and the platform keystore test,
# which skips where no keystore is reachable. Run from the repository root,
# on Linux with gnome-keyring and dbus installed. README.md says more.
set -euo pipefail

cargo build --release --locked --manifest-path scripts/secret-service-compat/Cargo.toml
cargo test --locked -p nocentraldb --lib --no-run
export NCDB_SECRET_SERVICE_COMPAT="$PWD/scripts/secret-service-compat/target/release/secret-service-compat"

# A keyring of its own: a fresh login keyring, unlocked with a password known
# only to this run, so nothing of the user's own keyring is read or changed.
keyrings="$(mktemp -d)"
trap 'rm -rf "$keyrings"' EXIT
export XDG_DATA_HOME="$keyrings"

dbus-run-session -- bash -c '
  set -euo pipefail
  head -c 24 /dev/urandom | base64 | tr -d "\n" | gnome-keyring-daemon --unlock --components=secrets >/dev/null
  cargo test --locked -p nocentraldb --lib -- --include-ignored --exact \
    keys::secret_service::compat_tests::an_entry_the_earlier_store_wrote_opens_the_same_keys \
    keys::secret_service::compat_tests::the_sdk_writes_its_entry_as_the_earlier_store_did \
    keys::secret_service::compat_tests::the_sdk_rewrites_an_earlier_entry_in_place \
    keys::tests::the_platform_keystore_keeps_the_keys_where_one_is_reachable \
    --nocapture
'
