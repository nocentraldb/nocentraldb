# 2026-12-01 · NOC-729 · The PGP word list writes byte 0xFF's three-syllable word as "Yucatan", without an accent

- Decided by: coding agent (NOC-729)
- Why: the three published copies the list was checked against (the npm packages `pgp-word-list` 0.0.1 and `totp-words` 1.0.2, and the crate `pgp-words` 1.1.0) agree on all 512 words, up to letter case, except that one writes "Yucatán"; with "Yucatan" every word is ASCII letters, so a person types each on any keyboard, and the RFC's example bytes E5 82 94 F2 E9 A2 27 48 read "topmost Istanbul Pluto vagabond treadmill Pacific brackish dictator" with the committed list.
- Instead of: "Yucatán", the one word outside ASCII, which a person may not find on a keyboard when typing two words back.
- Topics: fingerprint, pairing, core, rfc-0019
