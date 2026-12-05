# 2026-12-05 · NOC-803 · RFC 0004, 0005 and 0009 gain RFC 0022's inline file now, and its stored file once that is built

- Decided by: Carsten, 2026-12-05, NOC-802 option 1, with RFC 0022 decided on NOC-790
- Why: RFC 0022's follow-up tickets bring each file part into the decided RFCs it touches, and NOC-802 builds only the inline part now, so RFC 0004 takes the inline file's value, RFC 0005 `nc.file({ inline: true })`, `ncdb/file`, the lock key `inline` and a personal file field, and RFC 0009 its write, its read and `fileTooLarge`, each as RFC 0022 gives them; the stored file joins them with its build.
- Instead of: bringing all of RFC 0022 into the decided RFCs now, which would describe calls no release has for months; leaving the decided RFCs without the inline file, so that RFC 0022 alone would say what `nc.file` is.
- Topics: rfc-0004, rfc-0005, rfc-0009, files
