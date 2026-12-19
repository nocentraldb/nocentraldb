# 2026-12-13 · NOC-930, NOC-787 · A discard leaves no record on the device, at the relay or with the other members, and is no erasure acknowledgement

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q3
- Why: the owner accepted recommendation A: a discard leaves no evidence, nothing on the device, and nothing sent to the relay or the members. The notice says a discard is not an erasure acknowledgement. Erasure audits keep listing the device as missing.
- Instead of: a local record the app can read, an on-disk format change that proves nothing to anyone else; a signed statement the other members see, which needs a new control change, a wire format change and a relay rule, and still proves nothing.
- Topics: rfc-0009, erasure
