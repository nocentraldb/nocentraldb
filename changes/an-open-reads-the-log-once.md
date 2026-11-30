---
type: fix
tickets: [NOC-693]
introduced: cycle
components: [core]
---
## Symptom
Opening a database that already holds many changes took longer than it should. In Chromium, a warm reopen took about 3.5 s with 50,000 changes and about 0.95 s with 10,000.

## When
Every open of an existing database, natively and in the browser. The time grew with the number of changes in the log, whether or not a relay was reachable.

## Cause
The open read the whole log back from the database three times: once for each of two passes that fold what older cores parked, and once for the view. On a database with nothing for those passes to fold, two of the three reads were wasted.

## Fix
An open now reads the log once. The other passes read it only when they have something to fold.
