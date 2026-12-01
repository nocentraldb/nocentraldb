# 2026-12-01 · NOC-730 · `follow-mailbox` and `mailbox` carry the certificate and the mailbox record as a byte string of their canonical map

- Decided by: coding agent, NOC-730, as the default the owner decides on NOC-738
- Why: The owner's decision is pending on NOC-738, which recommends this choice. `admit` carries an admission the same way. The relay then checks and stores the exact signed bytes, refuses bytes that are not the canonical encoding with `malformed`, and hands out the stored record byte for byte.
- Instead of: nested CBOR maps inside the message, which the relay would re-encode before it stores or verifies them.
- Topics: relay, pairing, wire
