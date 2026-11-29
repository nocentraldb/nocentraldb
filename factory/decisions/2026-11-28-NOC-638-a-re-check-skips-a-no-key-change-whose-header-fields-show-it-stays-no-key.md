# 2026-11-28 · NOC-638 · A re-check skips a "no key" change whose header fields show it stays "no key"

- Decided by: coding agent, NOC-638
- Why: a new member receives the whole log before its key envelope, and its add verified every signature of that backlog a second time to leave each change "no key"; skipping only the changes for which `Checks::still_no_key` shows that checking again would give "no key" again (author known and still admitted at the generation, generation still without a key) gives the state a check would, so the fold result is the same in every arrival order.
- Instead of: skipping the whole re-check on an add, which is wrong: an add can make a key chain entry valid and so give a key, and a control change can turn a "no key" change into "not a member"; or a rewrite of RFC 0002's re-check, which RFC 0002 already permits for changes whose check cannot change ("the core may skip those when it checks again").
- What this changes: the `Checks` trait has `still_no_key(&HeaderFields)`, default `false`; checks may answer `true` only when `is_member` and `open` would give "no key".
- Topics: receive, convergence, membership, performance, rfc-0002
