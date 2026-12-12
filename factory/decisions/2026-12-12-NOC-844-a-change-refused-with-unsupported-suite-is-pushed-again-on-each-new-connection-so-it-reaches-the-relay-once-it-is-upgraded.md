# 2026-12-12 · NOC-844 · A change refused with `unsupported_suite` is pushed again on each new connection, so it reaches the relay once it is upgraded

- Decided by: pm, 2026-12-12, on NOC-844, carrying out the NOC-87 decision of 2026-11-10 ("the member keeps it, and pushes it again to an upgraded relay")
- Why: the relay names no version of its own. `welcome` carries the member id, the epoch and the spaces, and `challenge`'s version is the protocol version the relay picked, which does not change when the relay learns a suite. Upgrading a relay means redeploying it, which ends every connection, so the first connection to the upgraded relay carries the change. Before this, the SDK recorded `unsupported_suite` as a final refusal, and the change never reached the upgraded relay.
- Instead of: a new field on the wire that names the relay's version or the suites it knows, which would be a wire format change for the owner; or waiting for a higher protocol version in `challenge`, which a relay that only learns a suite never sends
- Topics: rfc-0007, rfc-0002, relay, sync, sdk-rust

The refusal stays recorded, and shows in `status.refused`, until the next connection. On each `welcome`, the member forgets the `unsupported_suite` refusals of every space it holds and pushes those changes again. A relay that still lacks the suite refuses them again, and the refusal is recorded again: at most once per connection, so nothing loops. `added` does not forget them. This narrows nothing of NOC-866, which keeps `unsupported_suite` beside the refusals NOC-839 makes final.
