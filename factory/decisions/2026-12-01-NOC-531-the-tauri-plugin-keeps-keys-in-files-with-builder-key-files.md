# 2026-12-01 · NOC-531 · The Tauri plugin keeps the databases' keys in files with the public Builder::key_files(dir)

- Decided by: Carsten, 2026-12-01, on NOC-531 (comment 159ad22a, agreeing with pm's proposal of comment b7ab8064)
- Why: an app's CI on macOS wrote a keychain entry for every database it opened and left it behind, since the plugin's key-file option was for its own tests only. `Builder::key_files(dir)` keeps each database's keys in `dir/<name>.keys` instead of the platform keystore, so CI never touches the keychain; `nc.deleteDatabase` deletes that file with its database.
- Instead of: keeping the option test-only, which leaves CI writing to the keychain; an in-memory mode, which keeps no data across a reopen.
- Topics: tauri, keys, public-names, rfc-0020
