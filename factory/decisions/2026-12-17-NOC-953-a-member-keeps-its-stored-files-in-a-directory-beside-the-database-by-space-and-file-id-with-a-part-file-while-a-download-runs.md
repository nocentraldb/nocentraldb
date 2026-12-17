# 2026-12-17 · NOC-953 · A member keeps its stored files in a directory beside the database, by space and file id, with a `.part` file while a download runs

- Decided by: pm, 2026-12-17, NOC-953; the owner approves it with the format PR that builds it, as every format change
- Why: RFC 0022 says a member keeps its stored files sealed in a directory beside its database, but not under which names. Natively the directory is `<database file>-files`; a stored file lies at `<space id>/<file id>`, both in lowercase hex, and holds its sealed bytes as the relay holds them, so an upload reads its parts from there and a download writes them as they arrive. A download in progress lies under the same name with `.part` appended and takes the file's name only once every chunk and the file id verified, so a file under its own name is always whole. A store that is no directory, such as the browser's private file system in step 5, uses the same names.
- Instead of: leaving the names to each implementation, as RFC 0022 did until now.
- Topics: rfc-0022, files, format
