# 2026-12-20 · NOC-853 · `stored_files` marks a file added on the device as unset until a write sets it

- Decided by: pm, 2026-12-20, NOC-853, in the review of #803
- Why: RFC 0022 deletes a stored file that no write sets ("Writing"). A mark kept per handle and only in memory would delete a file another handle of the same database had set, and after a crash it would leave files behind that the SDK would upload. The mark lives in the database: the table `stored_files` gains the column `unset`, 1 from `space.files.add` on this device until a write sets the file, 0 otherwise. A database from before gains the column with 0 for every row, since each file it holds came from the relay. It is a format change, so it comes as a pull request of its own before the SDK's calls use it.
- Instead of: a mark in the SDK's memory per open handle.
- Topics: rfc-0022, files, format
