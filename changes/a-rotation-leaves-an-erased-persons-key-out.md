---
type: fix
tickets: [NOC-974, NOC-960, NOC-962]
introduced: 0.1.0
components: [core, relay, sdk-rust, sdk-ts]
---
## Symptom

While an erasure was provisional, removing a member, adding a removed member back or raising a member's role left the space with one refused change, `membership_rule`. After a provisional erasure was taken back, every later rotation of the space key was refused in part the same way.

## When

In a space with one account, after a person was erased with the account's own sign-off, during the 7 days before the erasure became final, and for good after an admin took the erasure back.

## Cause

A rotation re-wrapped every person key that was not destroyed, including the key of the provisionally erased person, while the copy and the relay reject every re-wrap that the shred did not see, even one written after a take-back.

## Fix

A rotation no longer passes the key of an erased person to the new key generation, during the 7 days or after the erasure became final: once a person's key is shredded, nobody may recognize that person again, a member added back included. The rest of the rotation is accepted on every copy and at the relay. During the 7 days, the relay also gives the person's key to no member, so no member added or added back in that time receives it, and the space status no longer counts the key as missing. After a take-back, the person is no longer erased: the device that takes the erasure back re-wraps the key under the current key generation, members fetch it again, and every later rotation re-wraps it like any other. Nothing on disk or on the wire changes.
