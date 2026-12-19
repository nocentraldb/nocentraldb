# 2026-12-14 · NOC-852 · A file upload that received no part for 10 minutes may be taken over by another writer whose hashes give the same id

- Decided by: pm, 2026-12-14, NOC-852, under the owner's decisions of RFC 0022 (NOC-790)
- Why: a file upload is resumed only by the member that began it. Once an upload has received no part for 10 minutes, another writer of the space whose hashes give the same id takes it over, so another holder can finish it; the upload then begins anew for that member, and the parts the earlier member puts later fail.
- Instead of: an upload that only its first member can finish until it is dropped after 7 days.
- Topics: rfc-0007, rfc-0022, files, relay
