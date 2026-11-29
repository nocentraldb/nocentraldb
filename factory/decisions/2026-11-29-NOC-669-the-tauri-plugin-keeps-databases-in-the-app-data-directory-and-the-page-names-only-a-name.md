# 2026-11-29 · NOC-669 · The Tauri plugin keeps databases in <app data>/nocentraldb/<name>, Builder::dir changes the directory, and the page names only a name

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q3 A)
- Why: `init()` uses Tauri's `app_data_dir()`, which knows the app's identifier, and `Builder::new().dir(path).build()` is the one setting of the Rust side. The page passes a `name` under the browser's rule and never a path, so no page opens a directory outside the plugin's. There is no key file, since a desktop app has a keystore and a key file the page could reach would put the key where RFC 0003 keeps it from. The app's own Rust code gets no `Db` handle yet; it would be a second way to open with its own options.
- Instead of: also handing the app's Rust code the `Db` now, for example to sync with no window open (B); also offering `.key_file()` (C).
- Topics: tauri, rfc-0020, api, sdk-rust, keys, storage
