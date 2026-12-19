# 2026-12-13 · NOC-930, NOC-787 · `space.discard()` deletes this device's copy of a space this member left or was removed from, and returns the notice `spaceDiscarded`

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q1
- Why: the owner accepted recommendation A: `space.discard()`, in Rust `Space::discard()`, with the notice `spaceDiscarded`. RFC 0009 already reserves `space.discard` for a local ad-hoc space, so this is one name, not two. It widens that name to a space this member left or was removed from, and adds the notice `spaceDiscarded`.
- Instead of: `space.forget()`; `db.spaces.discard(id)`, which also reaches a space removed while it was still joining.
- Topics: rfc-0009, public-names, sdk-ts, sdk-rust, ad-hoc-spaces
- Supersedes: 2026-11-15-NOC-320-q9-discard-deletes-a-local-ad-hoc-space-only.md
