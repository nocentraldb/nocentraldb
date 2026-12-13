# 2026-12-13 · NOC-938 · `removeMember` refuses a device the account removed at once with `notAllowed`

- Decided by: pm, 2026-12-13, NOC-938
- Why: a device the account removed is never handed a newer account key, so waiting for one or answering `accountKeyNotTaken` would send the app into retries that can never succeed. `db.account.removeMember` tells "not handed yet" apart from "will never be handed" by the account space's own record of this device: when that record says removed, the call refuses at once with `notAllowed`, whose text says that this device was removed from the account.
- Instead of: waiting the bounded time and answering `accountKeyNotTaken`, as for a key that is only late.
- Topics: rfc-0009, rfc-0010, accounts, errors, security
