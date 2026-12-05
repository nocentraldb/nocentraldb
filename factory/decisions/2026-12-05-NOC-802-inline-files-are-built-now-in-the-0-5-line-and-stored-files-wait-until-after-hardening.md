# 2026-12-05 · NOC-802 · Inline files are built now, in the 0.5 line, and stored files wait until after hardening

- Decided by: Carsten, 2026-12-05, NOC-802 option 1
- Why: the first consumer needs images on notes; inline files need no relay change and no S3 and give it previews soon, for one lane taken from hardening, while stored files touch the relay and its costs. This partly revises NOC-777: RFC 0022's inline part is built now, its stored files, cache calls, quota, file deletion and `NcFile` stay after hardening.
- Instead of: building all of RFC 0022 now, which takes several weeks of one or two lanes and delays hardening by as much; keeping all of it after hardening (about April 2027), with placeholders for images until then.
- Topics: rfc-0022, files, roadmap
