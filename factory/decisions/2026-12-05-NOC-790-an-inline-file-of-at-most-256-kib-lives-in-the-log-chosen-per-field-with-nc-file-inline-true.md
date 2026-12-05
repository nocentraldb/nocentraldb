# 2026-12-05 · NOC-790 · An inline file of at most 256 KiB lives in the log, chosen per field with nc.file({ inline: true })

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: A preview should be local wherever the space is; it is set by a write as { bytes, name, type }, held in blocks of 64 KiB, can be personal, stays in the log until compaction, and a larger one is refused with fileTooLarge. The lock records inline: true, and the option is fixed once the field is added.
- Instead of: A type of its own, nc.inlineFile(); a larger limit such as 1 MiB.
- Topics: rfc-0022, files, schema, rfc-0005
