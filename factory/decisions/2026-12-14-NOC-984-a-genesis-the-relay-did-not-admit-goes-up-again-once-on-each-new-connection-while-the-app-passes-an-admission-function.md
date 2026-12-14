# 2026-12-14 · NOC-984 · A genesis the relay did not admit goes up again once on each new connection while the app passes an admission function

- Decided by: pm, 2026-12-14
- Why: a refused genesis was final on the device, so one failed admission (a backend down for a moment, an admission spent, a database not yet paired) kept the space off the relay for good, although RFC 0015 says the SDK fetches a new admission when the relay refuses a genesis again. On each new connection, not in a loop within one, the SDK forgets the refusal of such a genesis, whatever its code (`not_allowed`, `admission_failed`, `admission_invalid`, `admission_refused`), and of the space's changes the relay then refused with `unknown_space`, so the genesis goes up again, the function is called again, and once admitted the rest follows. Without an admission function nothing changes.
- Instead of: retrying within a connection after a backoff, which could call the app's backend in a loop; keeping the refusal final and leaving the retry to the app.
- Topics: admission, sdk, sync, rfc-0015, rfc-0009
