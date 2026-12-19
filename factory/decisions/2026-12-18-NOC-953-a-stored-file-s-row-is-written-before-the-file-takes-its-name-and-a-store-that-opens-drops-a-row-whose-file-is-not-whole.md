# 2026-12-18 · NOC-953 · A stored file's row is written before the file takes its name, and a store that opens drops a row whose file is not there whole

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: RFC 0022 says `stored_files` holds one row for each stored file the store holds whole. An add and a download write the file's row first and then give the file its name, so a file under its name always has its row; when the store opens, it drops a row whose file is not there whole, which an app that stopped between the two leaves.
- Instead of: giving the file its name first, which leaves a whole file without a row when the app stops in between.
- Topics: rfc-0022, files
