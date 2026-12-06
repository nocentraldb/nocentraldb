# 2026-12-06 · NOC-762 · A space gives an opaque causal version of objects, computed from the dependencies, and compares two

- Decided by: Carsten, 2026-12-02, NOC-760 option 1
- Why: an app or an agent that derives a result from objects, such as a summary, must tell whether the result covers every known change of its inputs, and whether two results each miss the other's changes. The member computes the version from the dependencies RFC 0002 already carries, so nothing changes in the change format, the log or what the relay sees. The app stores the version in the object it derives, and the comparison answers before, after, equal or concurrent. The public names, the version's text and the answer when the copy cannot tell are left to the owner's answer on their own tickets.
- Instead of: no version, so that each app records the change ids or clocks it saw itself.
- Topics: rfc-0009, sdk-api
