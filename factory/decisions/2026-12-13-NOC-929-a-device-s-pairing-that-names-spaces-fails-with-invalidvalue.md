# 2026-12-13 · NOC-929 · A device's pairing that names spaces fails with invalidValue

- Decided by: Carsten, 2026-12-13, NOC-929
- Why: a device still joins every space the account administers, so spaces named for it are a mistake the app hears about rather than one the SDK hides.
- Instead of: ignoring the spaces. A device limited to some spaces was not an option: the target picture, point 3, decided not to build it.
- Topics: rfc-0009, rfc-0010, rfc-0019
