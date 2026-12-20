# 2026-12-20 · NOC-1013 · Stored files take the public names pm proposed, in the SDKs and tiptap

- Decided by: Carsten, 2026-12-20, on NOC-1013: "Ja"
- Why: The names NOC-1013 lists, in its description and in its comment of 2026-12-20, 15:24 UTC:
  - Rust:
    - `nocentraldb::File { id, name: Option<String>, media_type: String, size: u64 }`
    - `FileMeta::new(size).name(..).media_type(..)` — *new*: the size sits in `FileMeta`, because sealing needs it up front; `space.files().add(reader, FileMeta)` stays as the RFC says
    - `space.files()` → `SpaceFiles`: `add`, `open(&File) -> FileState`, `keep`, `release`, `info(&File) -> FileInfo { size, local, last_opened }`, `subscribe`; *new*: `reader(&File) -> FileReader` (read a local file) and `save(&File, impl Write)` (export without the cache)
    - `FileState` (non-exhaustive): `Here`, `Remote`, `Fetching { received, size }`, `Waiting`, `Erased`, `Damaged { author }` — `Deleted` comes with deletion later (NOC-1001)
    - `db.files()` → `DbFiles`: `local_size()`, `subscribe(listener)`, event `FileEvent { space, file, state }`
    - `OpenOptions::files(FilePolicy::All)`, default `FilePolicy::OnDemand`
    - `SpaceStatus.files_waiting`, `SpaceStatus.file_quota`
  - TypeScript:
    - `space.files.add(bytes | Blob, { name, type })`, `open(file)` → `{ state, size, received?, author?, bytes(), blob(), stream() }`, `keep`, `release`, `info(file)` → `{ size, local, lastOpened }`, `save(file, sink)`, `subscribe(file, listener)`
    - `db.files.localSize()`, `db.files.subscribe(listener)`
    - open options `files: "all"`, `fileCacheLimit` (default 100 MiB)
    - types `NcStoredFile`, `NcFileState`, `NcFileInfo`, `NcFileEvent`; `status.filesWaiting`, `status.fileQuota`
  - Error codes (TS follows the Rust name):
    - `fileTooLarge` (exists; now also stored files over 1 GiB)
    - *new*: `fileQuota`, `notCacheable`, `unavailable` (add/save in the browser without a relay), `fileNotLocal` (read a file that is not here), `fileDamaged` (a chunk does not open)
  - tiptap:
    - `NcFile` with `NcFileOptions { render(target: NcFileTarget), place(file) => Promise<NcFileTarget | undefined> }`, `NcFileTarget = { space, id, field }`, attribute `alt` (as `NcMention.label`)
  - The comment of 2026-12-20, 15:24 UTC:
    1. `File`'s fields become private, read through `file.id()`, `file.name()`, `file.media_type()`, `file.size()` (an app could change public fields without effect).
    2. `FileState::Damaged { author }` names the member whose change carried the reference, as RFC 0022 says; `Fetching { received, size }` counts both in plaintext bytes.
    3. Until NOC-954 builds the copy on a move, `space.move` of an object that holds a stored file fails with the existing `notAllowed` and a new text `error.moveStoredFileLater` (as personal values are refused today). `FileMeta::new(size)` changes RFC 0009's "Public names" line on `FileMeta`; a "ja" also covers that RFC change.
- Instead of: other names.
- Topics: rfc-0009, rfc-0022, files
