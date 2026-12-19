# 2026-12-19 · NOC-1002 · A version 1 admission leaves a stored file limit unchanged

- Decided by: Carsten, 2026-12-19, on NOC-1002 (comment 4346c2d9: "B")
- Why: a version 1 admission leaves a stored file limit unchanged. Raising the limit takes a version 2 admission with a higher limit. No format change. This narrows NOC-493 (2026-11-23-NOC-493-a-new-admission-keeps-the-space-count-and-an-older-one-is-a-named-limit.md) for the file limit only: a later admission still replaces until, spaces and the admission key.
- Instead of: a later admission of either version replacing the file limit, as NOC-493's rule does for until and spaces (option A).
- Topics: rfc-0007, rfc-0015, admission, files, relay
- Supersedes: 2026-12-17-NOC-852-a-later-admission-replaces-the-file-bytes-as-it-replaces-until-and-spaces.md
