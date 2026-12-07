# 2026-12-07 · NOC-865 · Admission version 2 requires key 6, and version 1's layout stands as RFC 0015 writes it

- Decided by: Carsten, 2026-12-07, NOC-865 ("Ich stimme den Empfehlungen zu")
- Why: Q1, as recommended on NOC-865: "key 6 is required in version 2. An issuer sets no limit by writing version 1. A relay refuses a version 2 without key 6 with `malformed`. The core then has one case to handle, not two." Q2, as recommended on NOC-865: version 1's layout, as RFC 0015 writes it and NOC-469 built and pinned it by test vectors, is decided as written: "the key numbers of the admission map; the 32-byte relay id and identity, and the 64-byte signature; key 4 as the list of spaces, and its count; the context string "nocentraldb/relay-admission"; the text form `ncdb-admit-1:` with unpadded base64url; "after auth", and the count below the spaces; the two-device guarantee, and the vectors sentences."
- Instead of: Q1, key 6 optional in version 2, with a version 2 without key 6 read like version 1, which gives "no limit" two encodings.
- Topics: rfc-0015, admission, format
