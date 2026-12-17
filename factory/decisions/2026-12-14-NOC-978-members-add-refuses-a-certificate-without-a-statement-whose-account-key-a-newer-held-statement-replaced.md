# 2026-12-14 · NOC-978 · `members.add` refuses a certificate without a statement whose account key a newer held statement replaced

- Decided by: pm, 2026-12-14, NOC-978
- Why: RFC 0010 says an honest member's SDK that holds statement n refuses to add a certificate under an older account key. A certificate that carries no statement is still under an older key when a statement the device holds names that key and another held statement for the same recovery key has a higher number, the way RFC 0008 defines a superseded account key for the fold of one space. The add applies that rule over every statement the device holds and refuses with `invalidCertificate`, the code it gives a certificate whose own statement a newer one replaced.
- Instead of: judging a certificate without a statement only by its signature, as before.
- Topics: rfc-0009, rfc-0010, membership, accounts, errors, security
