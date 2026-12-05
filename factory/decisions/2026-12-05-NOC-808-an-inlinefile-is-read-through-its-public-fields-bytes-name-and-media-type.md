# 2026-12-05 · NOC-808 · An InlineFile is read through its public fields bytes, name and media_type

- Decided by: Carsten, 2026-12-05, NOC-808 option 1
- Why: NOC-804 decided the struct and the builder `.name(name)`, so a reader method cannot also be called `name()`. The fields are the ones NOC-804's struct holds, and reading them is plain. `#[non_exhaustive]` still means only `InlineFile::new` makes one, and since an app can change the fields after `new`, a write checks the 256 KiB limit again.
- Instead of: private fields with the getters `bytes()`, `media_type()` and `file_name()`, which nothing could change after `new`.
- Topics: rfc-0009, files, sdk-api
