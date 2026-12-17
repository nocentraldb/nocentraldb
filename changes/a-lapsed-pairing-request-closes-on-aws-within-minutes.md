---
type: fix
tickets: [NOC-965]
introduced: 0.4.0
components: [relay]
---
## Symptom
On the relay on AWS, a device that follows an account's pairing mailbox heard that a request lapsed only when someone paired again, which could be never. Each pairing call read the whole `pairing` table, so it cost more as the table grew.

## When
A pairing request lapses unanswered on a relay deployed on AWS.

## Cause
No timer runs between the relay's Lambda invocations. The relay deleted what lapsed only at the next pairing call, and did so by scanning the whole table.

## Fix
The relay now sweeps one mailbox when it reads that mailbox, and after it answers a `ping` from a connection that follows it. An idle connection pings every 5 minutes, so a follower hears `pairing-closed` with `"lapsed"` within 5 minutes, with no other call. Each sweep reads that mailbox's partition only. Each `ping` now costs one read of the table `connections`, about $0.06 a month at RFC 0007's cost example.
