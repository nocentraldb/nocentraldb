# 2026-12-18 · NOC-953 · A `.part` that fails its re-check, or ends inside a chunk, is cut back to the last chunk that verified, and the download resumes from there

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: RFC 0022 says a member resumes a broken download from the first chunk that did not verify. When a member checks its `.part` again before it resumes, a `.part` whose chunk does not verify, or that ends inside a chunk, is cut back to the end of the last chunk that verified, and the download resumes from there; it never starts again from the first byte while chunks that verified are held.
- Instead of: removing such a `.part` whole and downloading the file again from the first byte.
- Topics: rfc-0022, files
