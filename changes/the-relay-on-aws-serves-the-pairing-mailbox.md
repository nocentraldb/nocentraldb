---
type: feature
tickets: [NOC-731]
components: [relay]
---
## Problem
The relay on AWS answered every message of RFC 0019's pairing mailbox with `unknown_mailbox`, so a new device could not pair through it: only the relay server on SQLite kept the mailbox.

## Use
The relay on AWS now serves the pairing mailbox as the relay server does, with the same messages, limits and lifetimes. A deployment of the construct `Relay` gains the table `pairing` and an index `by_mailbox` on the table `connections`; deploy the new version of the construct before you rely on it. A request or a wait that lapsed is deleted when the relay next reads its mailbox, and the devices that follow the mailbox learn then that it closed. Pairing costs a few writes and a few Lambda invocations, well under a cent, and nothing while nobody pairs.
