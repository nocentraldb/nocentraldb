# 2026-12-17 · NOC-852 · An SDK reads admission version 2 from 0.7 on, and an older one reports `admission_invalid` for it

- Decided by: pm, 2026-12-17, NOC-852, under the owner's decisions on admission version 2 (NOC-854, NOC-865) and pm's decision on the admission codes (NOC-984)
- Why: NOC-984 gives a genesis whose admission text is no `ncdb-admit-` admission the code `admission_invalid` in `space.status.refused`. An SDK that reads only version 1 takes an `ncdb-admit-2:` text for no admission, so it reports `admission_invalid`, and the text never reaches the relay. The SDK reads version 2 from 0.7 on, the first release that carries it, so an app's backend knows which clients it may give version 2.
- Instead of: leaving the older SDK's answer unnamed, which tells a developer nothing about why the space stays refused.
- Topics: rfc-0015, rfc-0009, admission, sdk
