# 2026-11-11 · NOC-230 · Every device of the account sees a provisional erasure in `provisionalErasures` with the notice `erasurePending`, and an app must show it

- Decided by: Carsten, 2026-11-11, on NOC-230 (the names as proposed)
- Why: the 7 days protect the account's owner only if they see, on another device, an erasure that a stolen device performed. `SpaceStatus::provisional_erasures` lists each provisional erasure with its shred, its age on this device and whether this device's account may take it back (`can_undo`), and `NoticeCode::ErasurePending` reaches every device of the account, not only the performer's. RFC 0009 says an app must show it, since an app that shows nothing defeats the window. Recorded as a decision file by NOC-709; RFC 0009, "Sync and status" and "Public names", carries it.
- Instead of: a notice on the performer's device only, which a thief holds
- Topics: erasure, public-names, sdk-ts, sdk-rust, rfc-0009
