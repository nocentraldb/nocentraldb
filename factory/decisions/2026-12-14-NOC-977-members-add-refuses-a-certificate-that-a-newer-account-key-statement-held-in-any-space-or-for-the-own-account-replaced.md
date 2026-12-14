# 2026-12-14 · NOC-977 · `members.add` refuses a certificate that a newer account key statement held in any space or for the own account replaced

- Decided by: pm, 2026-12-14, NOC-977
- Why: RFC 0010 says an honest member's SDK that holds statement n refuses to add a certificate under an older statement. A device holds a statement wherever it learnt it: in a certificate or statement entry of any of its spaces, or as its own account's. Checking only the target space let an admin add a device its account had removed into a space that had not learnt the newer statement yet, although the admin's device knew it from another space. The refusal is `invalidCertificate`, the code the SDK already gives a certificate under a replaced key, with its text `certificateUnderReplacedKey`.
- Instead of: checking only the target space and the own account, as before; a new error code for the case, which would change the public API for a refusal apps already handle as `invalidCertificate`.
- Topics: rfc-0009, rfc-0010, membership, accounts, errors, security
