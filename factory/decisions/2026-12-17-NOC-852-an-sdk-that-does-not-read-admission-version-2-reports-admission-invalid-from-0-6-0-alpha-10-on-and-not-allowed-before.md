# 2026-12-17 · NOC-852 · An SDK that does not read admission version 2 reports `admission_invalid` from 0.6.0-alpha.10 on, and `not_allowed` before

- Decided by: pm, 2026-12-17, NOC-852, under the owner's decisions on admission version 2 (NOC-854, NOC-865), the owner's decision NOC-493 and pm's decision on the admission codes (NOC-984)
- Why: the SDK reads version 2 from the release that ships this change on. An SDK that does not read version 2 takes an `ncdb-admit-2:` text for no admission, so the text never reaches the relay. NOC-984 gives such a genesis the code `admission_invalid` in `space.status.refused`, which first shipped in 0.6.0-alpha.10; an earlier SDK leaves the space refused with `not_allowed`, as NOC-493 says. An app's backend can tell from this which clients it may give version 2.
- Instead of: leaving the older SDK's answer unnamed, which tells a developer nothing about why the space stays refused.
- Topics: rfc-0015, rfc-0009, admission, sdk
