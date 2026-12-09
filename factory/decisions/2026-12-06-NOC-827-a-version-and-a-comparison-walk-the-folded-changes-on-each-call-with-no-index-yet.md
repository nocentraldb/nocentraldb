# 2026-12-06 · NOC-827 · `space.version` and `space.compare` walk the folded changes on each call, with no index of changes per object yet

- Decided by: pm
- Why: a core choice below the SDK. It follows `space.moves.laterEdits`, which reads the log the same way, and RFC 0009 states the cost as "a walk of the log, which needs an index"; an index is an optimisation that changes no answer.
- Instead of: a persistent index of the changes that write each object, kept beside the log.
- Topics: impl, sdk-api
