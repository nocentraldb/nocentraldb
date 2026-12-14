---
type: fix
tickets: [NOC-984]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom
On a relay that admits new spaces through an admission, a new space whose admission failed was refused with `not_allowed`. Nothing said why, so the app could not tell a broken backend from a relay that admits no one, and the space never reached the relay, even after the backend worked again.

## When
When the app's `admission` function threw, gave a text that is no admission, or gave one the relay did not take.

## Cause
Every failure on the admission path kept the relay's first answer, `not_allowed`, and dropped the reason. The refused genesis was final on the device, so the space's later changes were refused with `unknown_space` too.

## Fix
`space.status().refused` names the reason in the genesis's entry: `admission_failed`, `admission_invalid` or `admission_refused`. Without a function, or when the relay refuses the genesis after taking the admission, the code stays `not_allowed`. While the app passes an admission function, a refused genesis goes up again once on each new connection, with the space's other changes, so the space reaches the relay once an admission holds. A new space's genesis now goes up in a push of its own.
