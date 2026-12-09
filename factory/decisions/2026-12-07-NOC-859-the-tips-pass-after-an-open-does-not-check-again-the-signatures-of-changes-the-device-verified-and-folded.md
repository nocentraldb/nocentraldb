# 2026-12-07 · NOC-859 · The tips pass after an open does not check again the signatures of changes the device verified and folded

- Decided by: Carsten (owner), 2026-12-07
- Why: after an open, the first write runs a one-time pass that opens every folded sealed change of the space's log to learn the heads and the highest clock (NOC-820). Checking each change's Ed25519 signature again was about 65% of that pass, about 4 s of 6.8 s at 81,000 changes natively (NOC-855). The device checked each of these signatures when it folded the change, and the view already trusts its own folded state when it reads records back. The pass still decrypts each payload with the space key of its generation.
- Instead of: checking every signature again and moving the pass off the write path, in steps in the background after an open (NOC-837's direction); or keeping the pass as it was, apart from reading less of each payload and reading the log in one scan.
- What this changes: `Checks::open_tips` serves only changes the log folded; `SealChecks` decrypts them without verifying the signature again (`seal::open_tips`). Every change received from the relay or written by the device is checked as before (`Checks::verify`, `Checks::open`). Nothing on disk or on the wire changes.
- Topics: core, performance, local-view, receive, crypto
