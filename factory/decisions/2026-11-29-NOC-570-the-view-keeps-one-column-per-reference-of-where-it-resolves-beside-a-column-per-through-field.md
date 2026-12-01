# 2026-11-29 · NOC-570 · The view keeps one column per reference of where it resolves, beside a column per through field

- Decided by: coding agent (NOC-570)
- Why: The column says whether the reference resolves (NULL when it does not) and where, the space whose copy holds the target, so the partial index needs no column per index and a page's `$targets` reads where each target is without resolving it again.
- Instead of: One boolean column per index for whether every reference it reads through resolves, which RFC 0018 sketches; it would duplicate the flag for two indexes through one reference and still need a resolution per row on read.
- Topics: rfc-0018, indexes, references, view, rfc-0004, rfc-0005, rfc-0006
