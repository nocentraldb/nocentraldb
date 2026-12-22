# 2026-12-22 · NOC-1008 · The relay's table alarms read throttled reads and writes per table and system errors per operation, and the project's budget is 30 USD a month

- Decided by: Carsten, 2026-12-22, on NOC-1008: "B; Budget auf 30 USD erhöhen"
- Why: option B of NOC-1008: "throttles from the two table-level metrics per table (read and write); system errors per operation on every table; the API alarm. Throttles on a secondary index are not seen."
- Instead of: option A of NOC-1008, "throttles and system errors per operation on every table, plus the API alarm", and option D, "table-level throttles only, plus the API alarm"; and the budget of 20 USD a month.
- Topics: relay, aws, alarms
