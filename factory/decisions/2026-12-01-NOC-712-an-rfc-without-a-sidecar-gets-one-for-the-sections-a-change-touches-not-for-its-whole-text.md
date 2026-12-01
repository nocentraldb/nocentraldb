# 2026-12-01 · NOC-712 · An RFC without a sidecar gets one for the sections a change touches, not for its whole text

- Decided by: owner (NOC-712, 2026-12-01, option 3, agreeing with pm's recommendation)
- Why: the first two RFC changes under the sidecar rule were small (one sentence in RFC 0009, one flag in RFC 0005), but a sidecar for the whole RFC meant hundreds of reference lines and, for RFC 0005, 113 review findings none of which concerned the change. The review stays proportional to the change, every changed section still gets its references, and the rest waits for NOC-708's retrofit question. It amends in part, and does not supersede, the NOC-524 decision of 2026-11-30 (new RFCs and every change to a decided RFC get a sidecar): an older RFC now gets its sidecar section by section.
- Instead of: the whole sidecar in the same PR (the rule until now); the whole sidecar first as its own PR, with the change waiting for it; reverting the RFC edit until a sidecar exists.
- Topics: factory, design-review, rfc
