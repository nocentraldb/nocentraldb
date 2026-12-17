# 2026-12-14 · NOC-983 · A pairing request gives the requesting member's id, as `memberId` and `IncomingPairing::member_id()`

- Decided by: pm, 2026-12-14, on NOC-983
- Why: an app that uses NoCentralDB must name, on the account's device, the member it pairs. Each request from `db.account.pairingRequests()` carries `memberId`, in the same form as every other member id the SDK returns and `members.remove` takes; in Rust `IncomingPairing::member_id()` returns a `MemberId`. It is on the request, so the app can name the member before and after the person accepts, and of a request the person declines; `accept` returns what it returned before. The SDK already holds the id: the relay names the member that posted the request, and the device lists a request only after checking that its invitation derives the same id. No wire or format change.
- Instead of: a new field on `accept`'s result only, which leaves a declined request without its member; or exposing the full invitation, which gives an app more than it needs.
- Topics: pairing, sdk, sdk-ts, sdk-rust, rfc-0019, rfc-0009
