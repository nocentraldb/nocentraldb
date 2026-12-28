---
type: fix
tickets: [NOC-1025]
introduced: 0.1.0
components: [relay]
---
## Symptom
In a space with more person-key records than fit into one message, about a hundred and more persons, every `person-keys` request was answered `too_large`, and no member of the space could fetch the person keys that open personal fields.

## When
Once a space held more person-key records than fit into one 23 KiB message, for example after a bulk import of people.

## Cause
The relay answered `person-keys` with every record of the space in one message.

## Fix
The relay answers `person-keys` in pages that each fit into one message, in person-key id order, with the id to ask again after (RFC 0007, "Pages of person-key records"). A request without a cursor gets the first page, so an older SDK reads the keys of that page instead of none.
