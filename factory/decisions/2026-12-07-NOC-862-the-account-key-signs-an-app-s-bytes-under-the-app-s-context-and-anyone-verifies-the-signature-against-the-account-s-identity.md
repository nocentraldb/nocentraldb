# 2026-12-07 · NOC-862 · The account key signs an app's bytes under the app's context, and anyone verifies the signature against the account's identity

- Decided by: Carsten, 2026-12-07, NOC-858 (option 1)
- Why: an app such as nexflow.it must prove that it acts for a NoCentralDB account. A device of the account signs bytes the app chooses, under a short context the app names; whoever knows the account's identity verifies it without a database. NoCentralDB signs a fixed prefix with the context and the bytes, so a signature from this call is never valid as a NoCentralDB record, and one app's context never verifies under another's. RFC 0009 names the calls, RFC 0003 the signed input and its context string, and test vectors pin it.
- Instead of: the other options of NOC-858, which leave the app without a way to prove the account.
- Topics: rfc-0003, rfc-0009, accounts, crypto, public-api
