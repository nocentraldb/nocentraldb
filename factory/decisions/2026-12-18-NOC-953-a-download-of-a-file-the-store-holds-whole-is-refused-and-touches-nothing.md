# 2026-12-18 · NOC-953 · A download of a file the store holds whole is refused, and touches nothing

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: A file the store holds whole has its row and its name; a download of it could only replace the file and its record. The store refuses such a download with an error of its own and touches neither the file nor its row.
- Instead of: downloading the file again over the one the store holds.
- Topics: rfc-0022, files
