---
type: breaking
tickets: [NOC-730]
components: [relay, core]
---
## Problem
A new device could join an account only with two codes that the app carries between the devices: two scans, or two texts copied by hand. RFC 0019 adds a pairing mailbox per account at the relay, so that the answer, or the request itself, can go through the relay. The relay did not have that mailbox yet.

## Use
The relay server (`ncdb-relay`, on SQLite) now serves RFC 0019's pairing messages for every account it serves. A device of the account follows the mailbox with `follow-mailbox`, which also publishes the account's mailbox record. A new device waits for an answer with `wait-pairing`, or posts a sealed request with `request-pairing`. The account's device answers with `send-pairing` or `answer-pairing`. Each request or wait lives 10 minutes. A member holds one at a time, and a mailbox holds eight. The relay reads no request and no answer: it checks their fixed sizes, 317 and 398 bytes. The SDK calls that use the mailbox (`waitForPairing`, `pairThroughRelay`, `requestPairing`, `pairingRequests`) come in later releases. The relay on AWS answers these messages with `unknown_mailbox` until its backend keeps the mailbox.

## Migration
For Rust code that uses the crate `ncdb-relay`, the enums `ncdb_relay::ErrorCode` and `ncdb_relay::wire::Request` gain variants. `ErrorCode` gains `UnknownMailbox` and `UnknownRequest`, and `Request` gains `Pairing`. A `match` without a wildcard arm needs arms for them. Code that converts an `ErrorCode` to an integer with `as` sees new numbers from `Unavailable` onwards; use `ErrorCode::code()`, the text the protocol sends, instead. An app that uses only the SDKs changes nothing.
