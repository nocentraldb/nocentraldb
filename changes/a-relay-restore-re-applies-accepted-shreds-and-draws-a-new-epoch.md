---
type: feature
tickets: [NOC-890]
components: [relay]
---
## Problem

A relay restored from a backup, such as DynamoDB point-in-time recovery, must re-apply every shred its restored log accepted and draw a new relay epoch before it serves a request again (RFC 0007, "Restores and the relay epoch"). No operator step did either, so a person-key record that a shred deleted could come back with a restore.

## Use

After restoring the tables, and while the relay stays closed, end the restore. On a self-hosted relay, with the server stopped:

```sh
ncdb-relay end-restore --database /var/lib/ncdb-relay/relay.sqlite
```

On AWS, invoke the relay's function with the operator's event `{"ncdb-relay":"end-restore"}`. A run that stops before the end names the space it stopped after, and you invoke `{"ncdb-relay":"end-restore","after":"<32 hex digits>"}` until the end line says `"state":"done"`. Either way it deletes the person-key record of every key an accepted shred in the restored log destroyed, keeps the record of a provisional shred, and draws the new epoch last. Then open the relay. `docs/relay-restore.md` walks through a whole restore, including the tables, the frames and the stored files on AWS.
