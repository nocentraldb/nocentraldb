---
type: fix
tickets: [NOC-1102]
introduced: 0.6.0
components: [sdk-ts]
---
## Symptom
`db.spaces.list()` or `db.find` could already know a removal from a space while the app's `db.spaces.subscribe` listener had not heard of it yet. And when the core could not start following the space list once, `db.spaces.subscribe` never called its listener, nor did any later `subscribe` of the space list, of `db.account.spaces()` or of `db.account.pairingRequests()`.

## When
Whenever a change was folded while the page waited for a call: always in a Tauri app, and in a browser when events were ready at once. The silent follow, whenever the core's first follow of one of those lists failed.

## Cause
The Tauri plugin's host sent a call's answer before the events that had waited for it, and the browser's core forwarded events on its own loop, which gives up a task before it delivers them. The three lists marked themselves as followed before they asked, and kept that mark when the ask failed.

## Fix
A change the database folded before a call now reaches the page before that call's answer, in a Tauri app and in a browser; the events a call causes still come after its answer. A follow that fails is asked again by the next `subscribe`.
