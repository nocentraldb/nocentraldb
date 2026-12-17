# 2026-12-13 · NOC-929 · A chosen space the pairing device cannot add the agent to refuses the whole pairing before anything is added or answered

- Decided by: Carsten, 2026-12-13, NOC-929
- Why: the pairing fails with `notAllowed` for a space where this device is no admin, and with `invalidValue` for a space it does not hold, for the account space, or for a space named twice, before anything is added or answered. Adding the agent where the device can and listing the rest would make the person carry the agent's invitation to an admin again: the second step the target picture removes.
- Instead of: adding the agent where the device can and listing the rest in `askAdmins`, as for a device.
- Topics: rfc-0009, rfc-0010, rfc-0019
