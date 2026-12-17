# 2026-12-14 · NOC-979 · A device of the account that left a space, or was removed from it, is not added to it again automatically

- Decided by: pm, 2026-12-14, NOC-979
- Why: the SDK adds only devices of the account that were never members of the space. A device that an admin removed, or that left the space itself, stays out until someone adds it explicitly. Adding it back on its own would undo a decision someone made.
- Instead of: adding every device of the account that is not a current member, which would re-add a device right after it left or was removed.
- Topics: rfc-0010, accounts, membership
