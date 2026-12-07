# 2026-12-06 · NOC-815 · A causal version's text is `v1.` and unpadded base64url of the space id and the sorted ids of the latest changes

- Decided by: Carsten, 2026-12-06, NOC-815 Q2
- Why: apps store the version and other members and the other SDK compare it later, so its text is a stored format that cannot change. It holds the space id, 16 bytes, and the ids of the latest changes that write the objects, 32 bytes each, sorted by their bytes, so the same changes give the same text everywhere; the prefix names the form's version.
- Instead of: hex of the same bytes, which is longer; a version byte inside the bytes with no text prefix.
- Topics: rfc-0009, sdk-api, formats
