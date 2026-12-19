# 2026-12-17 · NOC-953 · A member records each stored file it holds in a table `stored_files`, with its sealed size, whether the relay committed it and when it was last opened

- Decided by: pm, 2026-12-17, NOC-953; the owner approves it with the format PR that builds it, as every format change
- Why: `space.files.info` gives when this device last opened a file, `db.files.localSize` the bytes of every local file, and the SDK uploads the files the relay has not committed, also after the app restarts. The member's SQLite file gains a table `stored_files` (`space_id`, `file_id`, `sealed_size`, `committed`, `last_opened`), one row for each stored file its store holds whole. Like `shreds_held`, no fold computes it, a database from before gains it empty, and the view's format version stays.
- Instead of: no table, with the SDK asking `file-upload` again for every local file and keeping the last opening in memory only, so that `space.files.info` would forget it when the app restarts.
- Topics: rfc-0022, files, format
