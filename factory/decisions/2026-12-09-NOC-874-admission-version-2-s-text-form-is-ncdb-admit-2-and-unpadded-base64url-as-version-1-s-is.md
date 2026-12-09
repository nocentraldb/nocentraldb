# 2026-12-09 · NOC-874 · Admission version 2's text form is `ncdb-admit-2:` and unpadded base64url, as version 1's is

- Decided by: Carsten, 2026-12-09, NOC-874 ("OK")
- Why: as recommended on NOC-874: "unpadded base64url, exactly as for version 1. An issuer and a relay then use one encoder and one decoder for both versions, and the #692 vectors already use it."
- Instead of: padded base64 or hex, "a second encoding of the same kind of token".
- Topics: rfc-0015, admission, format
