# 2026-12-18 · NOC-953 · A download damaged in its size, its header or its id removes its `.part`, and one that broke off keeps it

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: A `.part` whose size, header or id does not match holds nothing a new download could resume from, so the store removes it. A download that broke off, or whose next chunk failed, keeps the chunks that verified in its `.part`, and a new download resumes after them.
- Instead of: removing the `.part` of every download that ends in an error.
- Topics: rfc-0022, files
