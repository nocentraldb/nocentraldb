# 2026-12-05 · NOC-790 · A stored file is held by its writer and each member whose app keeps it, and the app's cache decides what a device keeps

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: A phone or a browser tab cannot hold every original; keep and release manage a local copy, the SDK never evicts on its own, and the app decides from each file's size, whether it is local, when it was last opened (which never leaves the device), the total local size and an event when a load ends. files: "all" keeps every file. The log stays complete on every member; the originals are not in it.
- Instead of: Every member holding every stored file, as it holds the log.
- Topics: rfc-0022, files, sdk-ts, sdk-rust, local-first
