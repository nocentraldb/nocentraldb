---
type: feature
tickets: [NOC-658]
components: [relay, sdk-rust, sdk-ts]
---
## Problem

A member added to a space with a long history could read nothing of it until its first sync ended. Its key sits at the end of the log, so every earlier change waited for it, and the whole backlog was folded at once at the end. At 10,000 changes the space stayed unreadable for 33 s natively.

## Use

Nothing to call. Against a relay of this release, a joining device first asks for the space's control changes, then reads each change of its first sync as the change arrives. `db.spaces.get` finds the space at once, and `space.status()` reports how far the sync is `behind` while queries return what has arrived so far. At 10,000 changes the space opens after 0.014 s instead of 33 s, natively, on a local relay. The first sync as a whole takes about as long as before: shorter at 10,000 changes, longer at 3,000. Against an older relay, a device joins as before.
