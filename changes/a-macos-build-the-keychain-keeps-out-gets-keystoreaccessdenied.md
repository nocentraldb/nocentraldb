---
type: feature
tickets: [NOC-988, NOC-987]
components: [sdk-rust]
---
## Problem
On macOS, a build of an app that the keychain did not admit to the database's entry, such as a signed build after an unsigned developer build, failed to open with `keyStoreUnavailable`, whose message said to name a key file, which does not help.

## Use
A later build signed with an Apple-issued identity of the same team, with the app's code-signing identifier, opens the keys an earlier build kept, as before. A build the keychain keeps out now fails with `keyStoreAccessDenied`, on open and on `delete_database`, and nothing is deleted. Its message names the database's keychain entry and says what to do: allow the build in Keychain Access, which keeps everything, or open the database at a new path and pair the device again. A locked keychain stays `keyStoreUnavailable`.

```rust
match Db::open(OpenOptions::new(LOCK).path(dir)).await {
    Err(error) if error.code() == ErrorCode::KeyStoreAccessDenied => {
        // Tell the person: allow this build in Keychain Access, or pair this device again.
    }
    other => { /* ... */ }
}
```
