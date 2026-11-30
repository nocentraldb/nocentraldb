# 2026-11-30 · NOC-524 · pm checks an implementation PR against the RFC's sidecar, and one that follows its lines and contradicts none merges without the owner

- Decided by: Carsten, 2026-11-30, on NOC-524
- Why: the goal of the design review is fewer confirmations from the owner. Once an RFC's decisions are recorded and checked in its sidecar, the sidecar is the list of what is decided: an implementation PR quotes the lines its behaviour follows, and a behaviour a developer or member can see that stands on no line is a decision not taken, which goes to the owner. A PR that follows the lines and contradicts none is merged under "Agent, checked against a decided design".
- Instead of: using the reviewer's output for RFC PRs only.
- Topics: factory, design-review, merge-rule
