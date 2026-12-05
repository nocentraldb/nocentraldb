# 2026-12-05 · NOC-790 · An app writes many files with one space.files.add per file and one write that sets them all

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: The calls run at the same time, the SDK uploads in parallel, and an import writes each file's object before the document that embeds it; a list call would save the app a loop and the relay a few messages per file, which an import does not notice.
- Instead of: Also space.files.addAll and relay requests that take a list.
- Topics: rfc-0022, files, sdk-ts, sdk-rust
