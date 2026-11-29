# 2026-11-29 · NOC-658 · After any error to keys the SDK pulls as before

- Decided by: coding agent, NOC-658, accepted by pm
- Why: `keys` only lets a joining member open changes sooner; the pull brings every control change anyway. A relay from before the widened request answers `malformed` to its new fields and keeps the connection, so the SDK takes any error, an answer without key 6, a failed download or a `next` that does not move as the end of `keys`, and the pull then answers the space's own errors as it always did.
- Instead of: ending the connection on an error to `keys`, which would keep a member from joining through an older relay; telling errors apart, which adds cases the pull already handles.
- Topics: sdk, sync, rfc-0007
