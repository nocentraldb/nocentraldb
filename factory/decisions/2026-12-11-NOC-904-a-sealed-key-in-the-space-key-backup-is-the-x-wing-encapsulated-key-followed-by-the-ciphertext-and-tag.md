# 2026-12-11 · NOC-904 · A sealed key in the space-key backup is the X-Wing encapsulated key followed by the ciphertext and tag, in RFC 0019's order

- Decided by: Carsten, 2026-12-11, NOC-904 ("Option 1")
- Why: as recommended on NOC-904: the encapsulated key (1,120 bytes) first, then the ciphertext of the space key and its tag (48 bytes), is the order in which HPKE's single-shot seal returns them and the order RFC 0019 already uses for its sealed pairing request, so the project keeps one convention.
- Instead of: the ciphertext and tag first, then the encapsulated key, which no reason supports and which would differ from RFC 0019 and from the libraries.
- Topics: rfc-0010, format, crypto
