# 2026-12-05 · NOC-790 · A stored file is padded by the Padme rule before it is sealed

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: The padded size is the one thing the relay learns about a file without a key; Padme costs at most 12 % and about 3 % at 1 GiB.
- Instead of: Padding to a multiple of 64 KiB; no padding.
- Topics: rfc-0022, files, crypto, format
