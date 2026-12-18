# 2026-12-18 · NOC-953 · An add that gets more or fewer bytes than its size removes its `.adding` at once

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: Such an add is over and its `.adding` holds no file a write could name, so the store removes it at once. The removal of a leftover `.adding` on the store's next open stays for what a crash or a killed app leaves.
- Instead of: leaving it until the next open.
- Topics: rfc-0022, files
