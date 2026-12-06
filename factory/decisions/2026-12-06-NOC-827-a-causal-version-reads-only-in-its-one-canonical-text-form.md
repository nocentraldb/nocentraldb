# 2026-12-06 · NOC-827 · A causal version reads only in its one canonical text form, and any other text is no version

- Decided by: pm
- Why: it fixes which stored texts are refused. One form per version keeps "two equal texts are equal versions" true. A wrong prefix, padding or non-canonical base64url, a length that is not a space id and whole change ids, and change ids unsorted or repeated are each "a text that is no version", refused with `invalidValue`.
- Instead of: reading lenient forms and writing them back canonical.
- Topics: rfc-0009, sdk-api
