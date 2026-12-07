# 2026-12-07 · NOC-847 · Stored files are built now, in one lane reserved for them

- Decided by: Carsten, 2026-12-07, NEX-397 ("Lass es uns jetzt bitte einbauen. Lass uns eine Lane für diese Arbeit reservieren.")
- Why: the first consumer needs the originals of images on notes, not only their inline previews: its import with images comes before its waiting list opens, and the owner needs images in daily use. This amends the NOC-802 decision in part: its "stored files wait until after hardening" no longer holds, and the rest of it stands. Stored files, the calls for an app's cache, the quota and `NcFile` are built now, in the order of RFC 0022's follow-up tickets, in one lane held for this work alone, apart from the other lanes; the file deletion still comes later, before files need deleting.
- Instead of: keeping stored files until after hardening (about April 2027), with the inline preview alone until then.
- Topics: rfc-0022, files, roadmap
