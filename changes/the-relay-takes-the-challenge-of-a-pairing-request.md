---
type: breaking
tickets: [NOC-936]
components: [relay, sdk-rust, sdk-ts]
---
## Problem
Without a scan, the new device showed all 32 of its fingerprint words, because it could not learn which two the account's device would ask for. It can now show only those two.

## Use
The relay carries the positions from the account's device to the new device (RFC 0019, "The challenge"). A device that follows the mailbox sends `challenge-pairing` with two positions for an open request. The relay takes the first device's positions, sends them to the new device as `pairing-challenge`, and closes the request for the account's other devices with the reason `"challenged"`. `pairing-status` returns the positions to a new device that reconnected. From then on, only the device that challenged a request answers or declines it. Both relay backends, SQLite and AWS, keep the positions with the request. The SDKs of this release challenge a request when the person accepts it; the calls that let the new device show only the two words follow.

## Migration
The break runs both ways. A relay of this version takes an answer only for a request a device challenged, and an SDK from this release on challenges before it answers, which an older relay does not take. So pairing without a scan works only when the relay and the apps' SDK both come from this release on: update them together. Pairing with one scan and with the two codes is unaffected.
