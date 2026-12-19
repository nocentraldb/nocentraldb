---
type: feature
tickets: [NOC-890]
components: [relay]
---
## Problem

A relay restored from a backup, such as DynamoDB point-in-time recovery, must re-apply every shred its restored log accepted and draw a new relay epoch before it serves a request again (RFC 0007, "Restores and the relay epoch"). Nothing did the first, and only tests reached the second, so a person-key record that a shred deleted could come back with a restore.

## Use

The relay core ends a restore with `Relay::end_restore`, on SQLite and on AWS. It deletes the person-key record of every key an accepted shred in the restored log destroyed, keeps the record of a provisional shred, and then draws the new epoch. A run may stop after any space and the next run continues there; it draws the epoch only once every space is checked. Keep the relay closed until it reports `Done`.
