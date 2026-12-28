# The Linux keystore's entry across the move to zbus 6 (NOC-408)

Up to 0.8, the Rust SDK kept a database's key record in the Secret Service
through `zbus-secret-service-keyring-store` 1.0.1. It now carries the store
of that crate's upstream pull request #39, on `secret-service` 6 and
`zbus` 6 (`crates/nocentraldb/src/keys/secret_service/`). An existing device
must keep its keys, so the entry stays as it was: service `nocentraldb`, the
canonical path of the database's directory as its user, no target, the
attributes `service` and `username`, the label `keyring:{user}@{service}`, in
the `default` collection.

This folder is a Cargo workspace of its own, `secret-service-compat`, that
writes and reads an entry through the earlier store, with the call the SDK
made: `build("nocentraldb", user, None)`. Its `Cargo.lock` holds the
versions the SDK's `Cargo.lock` had (`secret-service` 5.2.0, `zbus`
5.19.0). It never goes into the product.

## What is checked

`crates/nocentraldb/src/keys/secret_service/compat_tests.rs`, ignored by
default, against a real Secret Service:

- an entry the earlier store wrote opens the same keys through the SDK's
  `from_store`;
- the item the SDK writes lies in the same collection, with the same
  attributes, the same label and the same content type as the one the
  earlier store wrote, and the earlier store reads its bytes;
- the SDK rewrites an earlier entry in place: the same item, which the
  earlier store then reads with the new bytes, and which is gone for both
  after a delete.

`keys::tests::the_platform_keystore_keeps_the_keys_where_one_is_reachable`
runs with them, so a database opens and reopens through the Secret Service.

What it does not check: gnome-keyring keeps no content type and reports
`text/plain` for every secret, so under gnome-keyring the comparison of
content types cannot tell them apart. The code sets
`application/octet-stream` for `set_secret`, as 1.0.1 did.

## Running it

On Linux with `gnome-keyring` and `dbus` installed (on Debian and Ubuntu,
`apt-get install gnome-keyring dbus`), from the repository root:

```sh
bash scripts/secret-service-compat/run.sh
```

It builds the program, then runs the tests in a D-Bus session of its own,
with a fresh login keyring under a temporary `XDG_DATA_HOME`, unlocked with a
random password; your own keyring is not touched. The workflow
`.github/workflows/linux-secret-service.yml` runs the same script.
