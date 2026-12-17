# 2026-12-13 · NOC-938 · When something is off, the app heals itself with the SDK's help instead of asking the user

- Decided by: Carsten, 2026-12-13, through the coordinator's queue (NOC-938)
- Why: "The same principle applies here too: as simple as possible for the user. If something is not right, an app should heal itself (ncdb can support it here), instead of demanding something from the user ('do a refresh'). It must still be secure and offer no point of attack."
- Instead of: an error that asks the user to act, such as syncing or refreshing, where the app and the SDK could recover by themselves.
- Topics: errors, usability, security, rfc-0009, factory
