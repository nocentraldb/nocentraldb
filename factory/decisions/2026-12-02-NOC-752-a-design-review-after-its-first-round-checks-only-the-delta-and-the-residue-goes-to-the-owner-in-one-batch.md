# 2026-12-02 · NOC-752 · A design review after its first round checks only the delta, and the residue goes to the owner in one batch

- Decided by: Carsten, 2026-12-02 (NOC-752, comment 58578aa8: "Option 1")
- Why: fresh full reviews of a large sidecar did not converge (#613: 6, 40, 5, 5, 1, 2, 1, 8 and 51 findings over nine rounds), because each new reviewer judged the same lines more strictly
- Instead of: a full review every round until clean, or merging with partly covered findings listed in the PR
- Topics: factory, design-review, rfc

The first round of an RFC pull request is a full review. Each later round checks only the previous round's findings and the sections whose text or sidecar lines changed since the head that round reviewed. A clean delta round ends the review. Statements that stay partly covered or unreferenced although they describe shipped behaviour go to the owner in one batch ticket, instead of a further round. A real problem is always fixed: a contradiction, a form error, or text that differs from the code.
