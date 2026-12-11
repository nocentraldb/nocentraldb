# 2026-12-11 · NOC-907 · Pairing the same member again counts its spaces as done and returns a fresh answer

- Decided by: Carsten, 2026-12-11, NOC-907
- Why: a pairing answer lost on its way to the new device, or a pairing that failed at a later space, left the member in the account's spaces but unpaired, and every retry with the same invitation failed with `alreadyMember`. A space where the invitation's member already is a member under a certificate of this account now counts as done: `pair` adds the member to the spaces it is still missing from and returns a fresh answer, sealed again to the same device's agreement key. A retry with the same invitation simply works: the fresh answer completes the pairing as the first would have. A member another account certified is still refused with `alreadyMember`.
- Instead of: answering first and adding afterwards, which leaves a device holding the account key in no space when the add is lost; or leaving `db.account.removeMember` as the only way out, which needs the recovery code and renews the account key.
- Topics: rfc-0010, rfc-0009, accounts, pairing
