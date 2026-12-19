# 2026-12-17 · NOC-852 · A later admission replaces the file bytes as it replaces until and spaces

- Decided by: pm, 2026-12-17, NOC-852, under the owner's decisions NOC-493 and NOC-854
- Why: NOC-493 makes a later admission for an identity replace its until, its spaces and its admission key, since an admission carries no time of issue. The file bytes of version 2 follow the same rule, so a later admission of version 1 leaves the identity with no file limit of its own, and the operator's `NCDB_FILE_BYTES` applies again (NOC-854). An older admission that has not lapsed brings its file bytes back with its spaces and until, as NOC-493 names for those.
- Instead of: keeping only an admission newer than the stored one, which NOC-493 turned down with an issue time and with never lowering a limit.
- Topics: rfc-0007, rfc-0015, admission, files, relay
