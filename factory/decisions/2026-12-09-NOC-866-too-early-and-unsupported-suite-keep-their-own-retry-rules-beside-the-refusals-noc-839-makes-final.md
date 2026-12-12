# 2026-12-09 · NOC-866 · `too_early` and `unsupported_suite` keep their own retry rules beside the refusals NOC-839 makes final

- Decided by: Carsten, 2026-12-09, on NOC-866 ("OK")
- Why: NOC-839's option 1 ends "Every other refusal stays final." Read alone, that sentence also covered `too_early` and `unsupported_suite`, which already have their own rules, and contradicted the decisions behind them. RFC 0002 and RFC 0007 give each of the two codes its own sentence before "any other refusal", so the RFC text was already consistent; this decision makes the decisions it cites consistent too. Nothing in the code changes.
- Instead of: making `too_early` and `unsupported_suite` final as well, which would change behaviour: an erasure's finalize could then never reach the relay, and a change in a suite the relay does not know would never reach an upgraded relay
- Topics: rfc-0007, rfc-0002, relay, sync, sdk-rust, erasure

"Every other refusal" in the NOC-839 decision of 2026-12-07 means the refusals other than `unknown_space`, `not_member`, `too_early` and `unsupported_suite`. `too_early` keeps its rule from NOC-230 and NOC-234 (the relay refuses an early finalize; the SDK keeps the change and pushes it again later). `unsupported_suite` keeps its rule from NOC-87 (the change waits for an upgraded relay and is pushed to it again).

This narrows, and does not supersede, the NOC-839 decision (2026-12-07-NOC-839-a-change-refused-because-its-space-or-member-was-missing-at-the-relay-is-pushed-again-once-the-relay-names-the-space-or-its-epoch-changes.md); the rest of it stands.
