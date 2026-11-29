---
type: breaking
tickets: [NOC-658, NOC-666]
components: [relay]
---
## Problem

`keys` answered only a member's key envelopes and the key chain, in one message. A member that joins a space could not read the control changes it needs before its first pull, and a space with many members would not fit into one 23 KiB answer.

## Use

`keys` takes the relay epoch and a position, and answers one page of every control change of the space after it. A deployment calls the relay core with a source of download URLs and the most log positions one answer may read:

```rust
let keys = relay.keys(&downloads, member, space, epoch, after, span).await?;
let message = ncdb_relay::wire::keys(req, space, &keys);
```

`Keys` holds `envelopes`, `chain` and `controls` as entries with their frames or download URLs, and `next`, the position to ask again after. `next` is `None` once the answer reached the head of the log.

## Migration

For code that embeds `ncdb-relay` (the WebSocket server and the Lambda function in this repository are updated):

- `Relay::keys(reader, space)` becomes `Relay::keys(&downloads, reader, space, epoch, after, span)`. Take `epoch` and `after` from `Request::Keys`, which now carries both, and pass the backend's bound as `span`.
- `Keys.envelopes` and `Keys.chain` are now `Vec<wire::Item>`, as an `entries` message carries them, and `Keys` gains `controls` and `next`.
- A `RelayStore` implements `read_controls_until(space, after, until, limit)`, the control entries of the range `(after, until]`.
