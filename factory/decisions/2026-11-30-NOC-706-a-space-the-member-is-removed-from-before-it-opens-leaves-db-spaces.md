# 2026-11-30 · NOC-706 · A space the member is removed from before it opens leaves `db.spaces`

- Decided by: pm on NOC-706, within NOC-659's design; replaces the limit NOC-654's decision names; the owner confirms it by approving #602
- Why: a space being joined whose member is removed before it opens can never open on that device, since the device never gets its key; listed as joining, it would show an app a space that never arrives. Once the relay answers `not_member` or `removed_member` for it, or the copy folds the member's removal, `db.spaces.list()` and `db.spaces.subscribe()` leave it out, in both SDKs, with no new field and no wire or on-disk change. A space removed after it opened stays listed with no role, as before.
- Instead of: keeping it listed as joining with no role, which never ends; listing it as open with no role and no model, which breaks the rule that only a joining entry has no model.
- Topics: sdk, sdk-rust, sdk-ts, rfc-0009
