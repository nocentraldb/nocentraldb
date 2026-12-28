# 2026-12-28 · NOC-1049 · A member's new pairing request replaces its open request, which the relay closes with the reason "replaced"

- Decided by: the owner (Carsten, 2026-12-28, NOC-1049: "Option A")
- Why: Option A, as the ticket states it: "A new request replaces the open one. The relay closes the member's open request with a reason such as `"replaced"` and takes the new one. No new API, and the stuck case disappears. This changes RFC 0019's rule of one open request per member."
- Instead of: Option B, as the ticket states it: "New API. (a) Read the database's open request and its state by id from any process. (b) Withdraw it from any process. The id is kept in the database."
- Topics: rfc-0019, rfc-0007, pairing
