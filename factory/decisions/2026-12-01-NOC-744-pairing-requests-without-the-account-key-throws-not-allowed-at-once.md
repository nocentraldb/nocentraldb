# 2026-12-01 · NOC-744 · `pairingRequests()` on a database that holds no account key throws `notAllowed` at once

- Decided by: Carsten, 2026-12-01, on NOC-744, as pm recommended (NOC-732)
- Why: Such a database can neither follow the mailbox nor open a request, so an empty list would hide a mistake in the app.
- Instead of: a report whose list stays empty and whose subscription follows nothing.
- Topics: sdk, pairing, rfc-0009, rfc-0019
