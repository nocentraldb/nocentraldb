---
type: fix
tickets: [NOC-1122]
introduced: 0.1.0
components: [core]
---
## Symptom
A field stayed unset for good in a program with a newer model, although a change had written it. The space status reported it among the parked operations as an unknown field, with a model version the program's own lock already had.

## When
When two programs open one native database, one with an older lock and one with an additive successor of it, and the program with the older lock folds a change that writes a field only the newer lock has, after the program with the newer lock has opened the database. That happens when the older program syncs and another member or device writes the new field.

## Cause
The older program parks the operation, since its lock does not know the field. An open with the newer lock folds parked operations only when its lock adds the field, and that had happened already, before the change arrived. No later open looked at the operation again.

## Fix
Every open now folds the operations parked as unknown that its lock knows, as RFC 0009 says an open does. A database that already holds such a field heals on the next open of the program with the newer lock, whichever version parked it. An ordinary open stays as fast: it looks only at the changes parked since the last open with the same lock, with one query, and reads the log no more often than before.
