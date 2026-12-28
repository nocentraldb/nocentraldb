---
type: breaking
tickets: [NOC-1049]
components: [relay]
---
## Problem
The relay's `pairing-closed` message had no reason for a pairing request that a newer request of the same device took the place of.

## Use
`ncdb_relay::wire::Closed` gains `Replaced`, which `wire::pairing_closed` writes as the reason `"replaced"`. The relay sends it from the change that lets a device's new request replace its open one.

## Migration
Rust code that embeds `ncdb-relay` and matches `wire::Closed` without a wildcard adds an arm for `Closed::Replaced`. Apps need no change: an SDK that does not know the reason reports it as `"lapsed"`.
