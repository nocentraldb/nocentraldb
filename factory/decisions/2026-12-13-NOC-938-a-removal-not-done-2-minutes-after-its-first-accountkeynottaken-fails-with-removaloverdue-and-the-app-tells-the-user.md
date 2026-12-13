# 2026-12-13 · NOC-938 · A removal not done 2 minutes after its first `accountKeyNotTaken` fails with `removalOverdue`, and the app tells the user

- Decided by: pm, 2026-12-13, NOC-938, under the owner's principle of 2026-12-13 that the app heals itself with the SDK's help, securely and with no point of attack; the 2 minutes and the code's name were picked in the PR at pm's request
- Why: removing a lost device is a security action, so the silent self-healing needs an end. A relay that withholds the newer account key may delay a removal, but must never hide that it has not happened. Once 2 minutes have passed since this open database first refused the member with `accountKeyNotTaken`, `db.account.removeMember` refuses it with `removalOverdue` instead, and writes nothing. The app then tells the user plainly that the device is not removed yet. The time is counted on the open database, from its first such refusal of that member.
- Instead of: retrying silently without end; a bound the app keeps itself, which the SDK would not make visible; a count of syncs, which a relay that refuses connections never advances.
- Topics: rfc-0009, rfc-0010, accounts, errors, security
