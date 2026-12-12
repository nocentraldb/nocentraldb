# 2026-12-07 · NOC-839 · A change refused because its space or member was missing at the relay is pushed again once the relay names the space or its epoch changes

- Decided by: Carsten, 2026-12-07, on NOC-839
- Why: `unknown_space` and `not_member` say that the space, or the member in it, is missing at the relay, not that the change is bad. After a relay lost a space, a member that pushed it before its creator did kept those refusals for good, and its changes never reached the others (NOC-818). Keeping the refusal recorded until the relay itself signals the change keeps it visible in the status while it holds, and retries at most once per connection or `added`, so nothing loops.
- Instead of: never recording these two codes as refusals and pushing the change again on every connection, which hides from the app that the relay turned it away and retries for ever a space that is never re-created; or forgetting them only when the relay epoch changes, which misses the member that saw the new epoch before it pushed
- Topics: rfc-0007, rfc-0002, relay, sync, sdk-rust

The owner chose option 1 of NOC-839, after pm's comment that showed the RFC 0002 wording that comes with it. The decision is those two texts:

- Option 1: a change the relay refused with `unknown_space` or `not_member` stays visible in `status.refused`. The device pushes it again once the relay names the space for it, in `welcome` or `added`, or the relay epoch changes: at most once per connection or `added`. Every other refusal stays final.
- RFC 0002, as pm's comment showed it: for `unknown_space` and `not_member`, the change is pushed again once the relay names the space again or its epoch changes. When something is wrong with the change itself, it stays refused, as today, with the one existing exception.

This amends in part, and does not supersede, the NOC-90 decision of 2026-11-10 (the relay's answers live in the view's log): its "every other code is recorded as the relay's refusal and the change is not pushed to that relay again, `unknown_space` after a refused genesis included" and its "a new relay epoch … keeps every refusal" no longer hold for `unknown_space` and `not_member`; the rest of NOC-90 stands.
