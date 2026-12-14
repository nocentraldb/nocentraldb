---
type: feature
tickets: [NOC-979]
components: [core, sdk-rust, sdk-ts]
---
## Problem
A new device joined the account's spaces only at pairing. A space created on one device after pairing, or one shared with that device later, never reached the account's other devices. A person with two devices did not see a new space on the second one in `db.spaces.list()`.

## Use
No app code is needed. Whenever a device of the account is an admin of a space and another device of the account was never a member of it, that device's SDK adds the other device as an admin. This happens when it creates the space (`db.spaces.create()`), when someone adds it to a space as an admin, and for a space an earlier pairing missed. The added device shows in `members.list()` like any member. Only pairing returns `deviceAdded` notices; a later add comes with no notice. Agents join no space automatically. A device that left a space, or that an admin removed from it, is not added again until someone adds it.
