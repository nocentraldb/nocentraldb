# 2026-12-01 · NOC-732 · A request that does not open with the device's mailbox key is neither shown nor declined; one that opens but names another member than its poster, or holds an invitation pairing does not take, is declined and never shown

- Decided by: coding agent, NOC-732
- Why: RFC 0019 declines the second kind. A request that does not open may be sealed to an older account key, which another device of the account that still holds it could open, so this device leaves it to the others rather than close it for all of them.
- Instead of: declining every request this device cannot open.
- Topics: sdk, pairing
