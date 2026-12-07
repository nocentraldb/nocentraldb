# 2026-11-12 · NOC-234 · A provisional erasure names the member that performed it, and the notice `erasurePending` says the erasure becomes final after 7 days

- Decided by: pm, 2026-11-12, on NOC-234
- Why: an app should show which device erased, so `ProvisionalErasure` carries `performer`, the member that wrote the shred, which the app looks up in `members().list()`; it is the only member id the space status names. The notice's text is "Personal fields were erased on a device of this account. The erasure becomes final after 7 days; until then an admin of this account can take it back." Recorded as a decision file by NOC-709; RFC 0009, "Sync and status" and "Public names", carries it.
- Instead of: a status without the performer, which leaves the account's owner unable to tell which device erased
- Topics: erasure, notices, texts, public-names, rfc-0009
