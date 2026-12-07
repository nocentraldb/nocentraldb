---
type: feature
tickets: [NOC-660]
components: [relay]
---
## Problem
A member that joins a space reads the space's control changes before its pull. The relay found them by reading the space's whole log, so every join read the log twice. On DynamoDB that cost about 27,500 read units for a space of 100,000 changes, and on SQLite it visited every row of the space.

## Use
Both relays now keep an index of a space's control changes alone and answer from it. A join of a space of 100,000 changes now costs at most about 180 read units on DynamoDB, beside its pull.

- **SQLite:** nothing to do. A relay builds the index when it opens a database written before it, in one pass over the log.
- **AWS:** after the deploy that adds the index `controls` to the `log` table, invoke the relay's function with `{"ncdb-relay":"index-controls"}` until it reports `completed` (docs/relay-deploy.md, section 5). Until then the relay reads the log as before. DynamoDB reads such an index only eventually consistent, so each control change carries a dense number and each space counts them: an answer still holds every control change, because the relay reads what the index lacks from the log itself.
