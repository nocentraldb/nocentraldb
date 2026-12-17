# 2026-12-14 · NOC-979 · An account device added to a space after pairing comes with no notice; pairing keeps its notices

- Decided by: pm, 2026-12-14, NOC-979
- Why: when a device of the account adds another one to a space outside pairing, no call of the app is running to return a notice. The added device is an ordinary member that `members.list()` shows, so there is no hidden reader, and RFC 0010 states the rule plainly. Pairing still returns one `deviceAdded` per space it added the new device to.
- Instead of: (A) the space status naming the account devices the SDK added there, a new public field that can come later as an additive one if apps ask for it; (B) `spaces.create` returning notices, which changes its return type and misses a space someone shared with the device.
- Topics: rfc-0010, accounts, membership, sdk-api
