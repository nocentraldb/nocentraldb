# 2026-12-13 · NOC-930, NOC-787 · The SDK discards a space on its own only when the app opened the database with `discardWhenRemoved`, and only once the relay also answered for it

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q2
- Why: the owner accepted recommendation A: opt-in when the database opens: `nc.open({ discardWhenRemoved: true })`, in Rust `OpenOptions::discard_when_removed`. Today a removed member keeps reading its copy; turning this on for every app would change behaviour without the app asking. An app that wants the target picture's behaviour, such as nexflow.it, turns it on. The SDK discards only after it folded the removal and the relay also answered `removed_member` for that space, since a removal's verdict can still flip (RFC 0008, "Two admins who remove each other"). A wrong discard can be repaired: a member still in the space joins it again from the relay.
- Instead of: on by default, with an opt-out; off, with only the explicit call discarding.
- Topics: rfc-0009, public-names, sdk-ts, sdk-rust
