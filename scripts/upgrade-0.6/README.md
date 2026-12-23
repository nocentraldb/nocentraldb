# Upgrade from 0.6.0-beta.4 (NOC-1040)

0.7 must open what 0.6.0-beta.4 wrote, with nothing migrated by hand and no
device paired again. Two tests check it with data that release wrote:

- **Native.** `crates/nocentraldb/tests/upgrade_0_6.rs` (part of
  `pnpm gates`, through the crate's tests) opens copies of the fixture in
  `crates/nocentraldb/tests/fixtures/0.6.0-beta.4/` with main's code.
- **Browser.** `scripts/sdk-browser/upgrade06.e2e.test.mjs` (the task
  `repo:sdk-browser`, run in CI by browser-view.yml in every engine) writes
  its data in the test: it first runs the package as npm published it at
  0.6.0-beta.4 (`scripts/sdk-browser/published.mjs` fetches the tarball and
  checks it against npm's integrity), then main's build on the same origin
  and in the same browser context, so main's build opens the same OPFS
  files and IndexedDB keys.

Both check the same things: each device keeps its account identity and
member id and asks for no recovery code again; the space, a project and its
tasks read; the change the phone wrote offline on 0.6 reaches the relay and
the laptop, and the laptop's next change reaches the phone, with no new
pairing; a second open finds the same and changes nothing the first open did
not (natively: the SQLite schema, the `meta` table and the key file; in the
browser: what the devices read, and no rebuild).

## The native fixture

`native/` is a Cargo workspace of its own that depends on
`nocentraldb = "=0.6.0-beta.4"` and the relay crates of the same release
from crates.io, never on the repository's crates. It writes:

- `laptop/`, `laptop.keys`: the device that created the account, its
  recovery code confirmed;
- `phone/`, `phone.keys`: a device paired into the account by text, opened
  with `pairing()`;
- `relay/relay.sqlite`: the relay server of 0.6.0-beta.4 on SQLite, which
  confirmed every change but the phone's last one;
- `fixture.txt`: the identity, the member ids, the space, the objects and
  the pending change the test checks.

The databases sit under key files, as on a machine without a platform
keystore. The test copies the fixture before it opens it, so the committed
files never change. It opens the devices with
`fixtures/0.6.0-beta.4/model.lock.json`, the lock they were written with, as
an app keeps its lock across an upgrade of the SDK.

To write it again, from the repository root:

```sh
rm -rf crates/nocentraldb/tests/fixtures/0.6.0-beta.4/{laptop,phone,relay,laptop.keys,phone.keys,fixture.txt}
out=$(mktemp -d)/fixture
cargo run --release --locked --manifest-path scripts/upgrade-0.6/native/Cargo.toml -- "$out"
cp -R "$out"/. crates/nocentraldb/tests/fixtures/0.6.0-beta.4/
```

The ids and keys differ on each run; the test reads them from
`fixture.txt`.
