# 2026-12-07 · NOC-829 · Until NOC-828, a causal version's text can differ between copies while one holds a change it cannot fold, and compare answers unknown then

- Decided by: Carsten, 2026-12-07, NOC-829 option 1
- Why: the causal version as NOC-827 builds it counts only the changes a copy folded. A copy that holds a change parked whole because its core cannot read it (an unknown suite, kind, header format or key, payload format or key), as a newer core may write, or rejected while it waits, as for its key envelope, can give another text for the same changes, and `space.compare` answers "unknown" where it names such a change or must walk past one, so it never gives a wrong order. This holds until NOC-828 reads which objects such a change writes without folding it. The NOC-815 Q2 decision, the same text for the same changes everywhere, stays the goal. RFC 0009's "At 0.1" line lists the causal version among what 0.1 does not build and states this limit, and so does the change fragment.
- Instead of: holding #676 until NOC-828 makes the text equal in these cases too.
- Topics: rfc-0009, sdk-api
- Supersedes: 2026-12-06-NOC-827-until-noc-828-a-causal-version-counts-only-folded-changes-and-a-comparison-that-cannot-see-past-a-parked-or-rejected-change-answers-unknown.md
