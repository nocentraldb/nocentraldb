# 2026-12-09 · NOC-828 · The same read changes give the same causal version text, and a change a copy cannot read yet counts like one it has not received

- Decided by: Carsten, 2026-12-09, NOC-845 option 1
- Why: which objects a change writes lies in its encrypted, versioned content, so a copy that cannot read a change, because it needs a newer core or waits for its key, cannot know its objects and cannot count it. RFC 0009 states this as the rule: the same read changes give the same text, equal texts are still equal versions, and apps compare with `space.compare`, which answers "unknown" where it needs such a change and never a wrong order. The texts of two copies agree again once the one that could not read the change gets the upgrade or the key. The API, the code and the formats do not change.
- Instead of: a space-wide signal in `space.version` that the copy holds a change it cannot read yet (noisy, and one more public name in both SDKs); or a promise that every future change format keeps its dependencies and object ids readable to older cores (binds every future format and does not help with a missing key).
- Topics: rfc-0009, sdk-api
- Supersedes: 2026-12-07-NOC-829-until-noc-828-a-causal-version-s-text-can-differ-between-copies-while-one-holds-a-change-it-cannot-fold-and-compare-answers-unknown-then.md
