---
type: breaking
tickets: [NOC-936]
components: [relay, sdk-rust, sdk-ts]
---
## Problem
Without a scan, a device of the account accepted a pairing request with two words the person typed, at positions only that device knew. The new device could not show just those two words, so it had to show all 32, and nobody stopped a second device of the account from asking for other words of the same request.

## Use
The relay carries the positions from the account's device to the new device (RFC 0019, "The challenge"). A device that follows the mailbox sends `challenge-pairing` with two positions for an open request; the relay takes the first device's positions and no later ones, sends them to the new device as `pairing-challenge`, and closes the request for the account's other devices with the reason `"challenged"`. `pairing-status` returns the positions to a new device that reconnected. From then on, only the device that challenged a request answers or declines it. Both relay backends, SQLite and AWS, keep the positions with the request. This release's SDKs challenge a request when the person accepts it; the calls that let the new device show only the two words follow.

## Migration
A relay of this version refuses an `answer-pairing` that carries an answer for a request no device challenged, with `not_allowed`. An SDK from before this release accepts a request without sending a challenge, so pairing without a scan fails through this relay until the app updates to this release's SDK. Pairing with one scan and with the two codes is unchanged. Update the apps' SDK before or together with the relay.
