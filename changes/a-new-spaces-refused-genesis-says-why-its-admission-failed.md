---
type: fix
tickets: [NOC-984]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom
On a relay that admits new spaces through an admission, a new space whose admission failed was refused with `not_allowed`. Nothing said why, so the app could not tell a broken backend from a relay that admits no one.

## When
When the app's `admission` function threw, gave a text that is no admission, or gave one the relay did not take.

## Cause
Every failure on the admission path kept the relay's first answer, `not_allowed`, and dropped the reason.

## Fix
`space.status().refused` names the reason in the genesis's entry: `admission_failed`, `admission_invalid` or `admission_refused`. Without a function, or when the relay refuses the genesis after taking the admission, the code stays `not_allowed`.
