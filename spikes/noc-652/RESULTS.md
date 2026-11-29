# NOC-652 spike results (2026-11-29)

Container: Ubuntu 24.04.5, `libwebkitgtk-6.0-4` 2.52.6-0ubuntu0.24.04.2 (the
same WebKit source as `libwebkit2gtk-4.1-0` 2.52.6, which Tauri/wry uses),
Xvfb with software rendering. Chromium 158 is Playwright's pre-installed build.

## 1. Reproduction (probe, features FileSystem, AccessHandle, StorageAPI on)

| Step in a dedicated worker                                              | Result                                                       |
| ----------------------------------------------------------------------- | ------------------------------------------------------------ |
| `navigator.storage.getDirectory()`                                      | works                                                        |
| `getFileHandle('probe.bin', {create: true})`, `getFile()`               | work                                                         |
| `FileSystemSyncAccessHandle`, `createSyncAccessHandle` on the prototype | both defined                                                 |
| `createSyncAccessHandle()`                                              | `NotSupportedError: Backend does not support this operation` |
| `createSyncAccessHandle()` again, same file                             | `InvalidStateError: The object is in an invalid state.`      |
| `createWritable`                                                        | not defined (`FileSystemWritableStream` stays off)           |

With the real `opfs-sahpool` (sqlite-wasm-vfs 0.2.0, the same code path as
0.3.0's `acquire sync access handle`): the first worker fails with
`NotSupportedError`, the next one with `InvalidStateError`, as in the report.

## 2. Cause, in WebKitGTK 2.52.6's source (tag `webkitgtk-2.52.6`)

`Source/WebKit/NetworkProcess/storage/FileSystemStorageHandle.cpp`,
`createSyncAccessHandle()`: it takes the file's exclusive lock, opens the
file, then calls `IPC::SharedFileHandle::create(...)` to pass the file to the
web process; when that returns nothing, it answers `BackendNotSupported`
(the `NotSupportedError`) **without releasing the lock**, so every later
attempt on that file answers `InvalidState`.

`Source/WebKit/Platform/IPC/SharedFileHandle.cpp`:

```cpp
#if !PLATFORM(COCOA)
std::optional<SharedFileHandle> SharedFileHandle::create(FileSystem::FileHandle&&)
{
    return std::nullopt;
}
#endif
```

So on every non-Apple port the sync access handle is not implemented. No
setting, feature flag or environment variable reaches it; it is compiled in.

Upstream fixed it on `main` on 2026-08-01: commit ee3749dd48a2
(318384@main), "[GLib] Enable file system API", bug
https://bugs.webkit.org/show_bug.cgi?id=231818 ("[GLIB] Implement
FileSystemSyncAccessHandle read() and write() on glib platforms", RESOLVED
FIXED). It implements `SharedFileHandle` over Unix file descriptors, turns
`FileSystem`, `AccessHandle` and `FileSystemWritableStream` on by default for
GTK and WPE, adds the lock release on the failure path, and enables the WPT
`fs/` tests for GLib.

The fix is not in any release: the tags `webkitgtk-2.54.0` to `2.54.3` still
have the stub (checked file by file). It ships with the next stable series
cut from `main` after August 2026 (2.56, by the usual six-month rhythm about
March 2027; an inference, not an announcement), unless it is backported.

Playwright's WebKit on Linux, which our CI uses, is built from recent WebKit
trunk, which explains why opfs-sahpool passes there (inference; not checked
against Playwright's build revision).

## 3. Bench: SQLite in a worker, 3 runs each (median shown)

Work: 500 single-row transactions (about 210 bytes a row), one transaction of
10,000 rows, one of 20 x 1 MiB blobs, a LIKE scan; database 23.2 MB. "Reopen"
is a fresh worker that opens the database the previous one wrote.

|                                 | WebKitGTK 2.52.6 memory | WebKitGTK relaxed-idb | WebKitGTK opfs-sahpool | Chromium memory | Chromium relaxed-idb | Chromium opfs-sahpool |
| ------------------------------- | ----------------------- | --------------------- | ---------------------- | --------------- | -------------------- | --------------------- |
| per single-row transaction      | 0.12 ms                 | 0.12 ms               | fails                  | 0.04 ms         | 0.04 ms              | 6.6 ms                |
| 10,000 rows in one transaction  | 80 ms                   | 83 ms                 | fails                  | 81 ms           | 72 ms                | 196 ms                |
| 20 MiB of blobs                 | 110 ms                  | 118 ms                | fails                  | 92 ms           | 98 ms                | 1,384 ms              |
| reopen 23 MB (install, preload) | n/a                     | 178 ms                | fails                  | n/a             | 269 ms               | 17 ms                 |

relaxed-idb runs at memory speed because it is memory: it loads the whole
database into the worker's memory on open, and copies changed pages to
IndexedDB asynchronously after each commit. It accepts only
`PRAGMA synchronous=off`.

### relaxed-idb after a hard kill (WebKitGTK)

The write phase (50 single-row transactions, 1,000 rows, 2 MiB), then every
WebKit process is killed with SIGKILL N ms after the last COMMIT returned;
a new process reopens the database. 6 runs each:

| N      | Survived                         |
| ------ | -------------------------------- |
| 0 ms   | 0 of 6: the table itself is gone |
| 10 ms  | 0 of 6                           |
| 50 ms  | 6 of 6                           |
| 250 ms | 6 of 6                           |

In an earlier series with less data (200 transactions, 1,000 rows, no blob),
1 of 5 kills at 0 ms lost everything. A loss was always all of the not yet
copied commits together, back to an older, readable state; no run left a
corrupt database. After a clean exit (2 s wait) 3 of 3 survived.

## 4. Size (wasm, release, opt-level s, LTO)

| VFS linked in         | raw       | gzip -9 |
| --------------------- | --------- | ------- |
| none (memory only)    | 1,037,727 | 453,648 |
| sahpool               | 1,106,544 | 475,064 |
| relaxed-idb           | 1,168,566 | 494,584 |
| relaxed-idb + sahpool | 1,223,922 | 509,307 |

relaxed-idb adds about 117 KB raw, 34 KB gzip, next to sahpool.

## 5. What the SQLite wasm crates offer today

- The core pins `sqlite-wasm-rs =0.6.3` and `sqlite-wasm-vfs =0.3.0`
  (`crates/ncdb-core/Cargo.toml`). 0.3.0 has one feature, `sahpool`.
- `relaxed-idb` (IndexedDB) exists only up to `sqlite-wasm-vfs` 0.2.0 (and in
  `sqlite-wasm-rs` 0.4.x as a feature). 0.2.0 builds on `rsqlite-vfs` 0.1 and
  `sqlite-wasm-rs` 0.5, so it does not combine with the pinned 0.6.3: taking
  it means vendoring its 963 lines and porting them, or downgrading SQLite's
  wasm crates.
- The memory VFS (`memvfs`, in `rsqlite-vfs`) is the default where OPFS is
  missing, and the SDK refuses to open on it (NOC-347).
- How the SDK chooses: `ncdb_core::view::browser::install` installs
  opfs-sahpool as the default VFS; `Storage::Memory` only when OPFS is
  missing (no API, or the OPFS root refused); any other failure, such as
  this one, is an error (`OpfsSAHError`), which surfaces as
  "acquire sync access handle: ...".
