# 2026-12-07 · NOC-660 · keys reads a space's control changes from an index that holds them alone, on SQLite and DynamoDB

- Decided by: Carsten (2026-11-29, NOC-654 Q4); built in NOC-660
- Why: reading the log's range made `keys` read every sealed change of the space once more on every join: on DynamoDB about 27,500 read units, about 0.0035 USD, for a space of 100,000 changes; on SQLite every row of the space. The control changes are few beside the sealed ones, so an index of them alone makes `keys` read about what it returns. On SQLite and Postgres it is a partial index of the log on (space, position) for control changes; on DynamoDB it is a global secondary index of `log`.
- Instead of: keeping the range read with a filter, which RFC 0007 said before; raising the bound one answer may read, which lowers the number of answers but not what DynamoDB bills.
- Topics: relay, aws, rfc-0007
