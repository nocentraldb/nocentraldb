# 2026-12-06 · NOC-827 · A causal version counts only folded changes, and a comparison that names a parked or rejected change answers unknown

- Decided by: pm
- Why: a change the copy holds parked whole (another model, an unknown format or key) or rejected cannot be read there, so the copy cannot tell which objects it writes or what it depends on. Counting only folded changes, and answering "unknown" for a version that names such a change, as for a change the copy does not hold, never claims an order the copy cannot see. It is a safe subset of RFC 0009, "The causal version of objects": two members on different models can give different versions for the same changes, which NOC-828 takes up.
- Instead of: refusing `version` while the space holds such changes.
- Topics: rfc-0009, sdk-api
