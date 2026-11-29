# 2026-11-29 · NOC-658 · One keys answer reads at most 65,536 log positions on SQLite and 10,000 on DynamoDB

- Decided by: coding agent, NOC-658, accepted by pm
- Why: RFC 0007 lets each backend bound how much of the log one `keys` answer reads. On SQLite a range read skips a sealed row's frame, so 65,536 rows take milliseconds. On DynamoDB the `Query` reads and bills every item of the range before its filter, about 1,000 items of 1 KiB per 1 MB page, so 10,000 positions keep one answer to about ten `Query` pages, well inside one Lambda invocation.
- Instead of: one bound for every backend, which is either too small for SQLite or too large for one invocation; counting control changes found instead of positions read, which leaves a long run of sealed changes unbounded on DynamoDB.
- Topics: relay, aws, rfc-0007
