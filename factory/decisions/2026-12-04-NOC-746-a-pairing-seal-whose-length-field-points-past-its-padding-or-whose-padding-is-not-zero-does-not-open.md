# 2026-12-04 · NOC-746 · A pairing request or answer whose length field points past its padded plaintext, or whose padding is not zero, does not open

- Decided by: Carsten, 2026-12-04, on NOC-746, as pm recommended (NOC-732)
- Why: The SDK never writes either, so a deviation is a bug or a forgery; refusing it keeps one reading of the padded plaintext on every member.
- Instead of: a lenient reader that refuses only a length field past the plaintext and ignores the padding bytes.
- Topics: pairing, format, crypto, rfc-0019
