# 2026-12-18 · NOC-953 · A store runs at most one download and one add of the same file at a time

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: Two downloads of one file would append to one `.part` from their own positions, and the first to finish would name a file that is not whole. A second download of a file is refused with an error of its own while the first runs. Each add has a random name of its own, so two adds never share an `.adding`, and no download or add shares a `.part` or `.adding` with another.
- Instead of: letting several downloads of a file run at once.
- Topics: rfc-0022, files
