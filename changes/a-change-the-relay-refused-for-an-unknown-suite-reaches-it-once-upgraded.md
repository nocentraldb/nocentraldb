---
type: fix
tickets: [NOC-844]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
A change the relay refused with `unsupported_suite` stayed refused for good. It never reached the relay, not even after the relay was upgraded to know the change's suite, and `db.sync.current()` kept counting it as refused.

## When
A device wrote a change in a suite its relay did not know yet, and the relay was upgraded later.

## Cause
The SDK recorded `unsupported_suite` as a final refusal, like a refusal of the change itself. RFC 0007 says such a change waits for an upgraded relay.

## Fix
The SDK pushes a change refused with `unsupported_suite` again on each new connection. The first connection to the upgraded relay carries it. Until then it shows as refused.
