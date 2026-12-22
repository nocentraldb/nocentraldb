---
type: fix
tickets: [NOC-1025]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
After writing personal fields of many people into one space, about a hundred and more, the device stayed offline for good: every connection ended without a reason, the person keys never reached the relay, and the spaces after that one stopped syncing. Other devices could not read those personal fields.

## When
Once a space held more person-key records waiting to be put than fit into one 23 KiB message, for example after a bulk import of 2134 people.

## Cause
The SDK sent every waiting record of a space in one `put-person-keys` message, which the relay closes the connection on, and read `person-keys` as one answer.

## Fix
The SDK puts the records in requests that each fit into one message, marking each request's records done as the relay answers it, and fetches every page of `person-keys` (RFC 0007, "Pages of person-key records"). It needs a relay that pages `person-keys` to read the keys of a large space. An older relay answers such a space with `too_large`: the sync status then names `too_large`, the keys of that space wait, and the other spaces keep syncing.
