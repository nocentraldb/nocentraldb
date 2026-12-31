---
type: fix
tickets: [NOC-1102]
introduced: 0.6.0
components: [sdk-ts]
---
## Symptom
In a Tauri app, `db.spaces.list()` or `db.find` could already know a removal from a space while the app's `db.spaces.subscribe` listener had not heard of it yet. And when `spaces.follow` failed once, `db.spaces.subscribe` never called its listener, nor did any later `subscribe` of the space list, of `db.account.spaces()` or of `db.account.pairingRequests()`.

## When
With `core: tauri()`, whenever a change was folded while the page waited for a call. The silent follow, whenever the core's first follow of one of those lists failed.

## Cause
The plugin's host sent a call's answer before the events that had waited for it. The three lists marked themselves as followed before they asked, and kept that mark when the ask failed.

## Fix
The host sends the events that waited before a call's answer, and the events the call causes after it. A follow that fails is asked again by the next `subscribe`.
