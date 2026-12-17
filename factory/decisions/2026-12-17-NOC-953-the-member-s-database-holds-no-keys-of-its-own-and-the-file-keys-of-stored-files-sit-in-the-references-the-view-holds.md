# 2026-12-17 · NOC-953 · The member's database holds no keys of its own, and the file keys of stored files sit in the references the view holds

- Decided by: pm, 2026-12-17, NOC-953, in the design review of the format PR #789; the owner approves it with #789, as a change to key handling
- Why: RFC 0006 said that the database holds no keys. RFC 0022, "How a field refers to a stored file", puts a stored file's file key into its reference, and RFC 0004, "Stored files", makes the reference the basic value of the file's field, which the view folds and holds as it holds every field's value. Once the core folds that field (NOC-953), the database holds the file key of every stored file a field that is not personal references. RFC 0006 now says that its database holds no keys of its own, names where the file keys sit, and adds them to what a lost device means, as GENESIS principle 4 asks. A personal file's key is held only while its person key is, as every personal field's value.
- Instead of: leaving RFC 0006's sentence as it was, which the view no longer matches.
- Topics: rfc-0006, rfc-0022, files, keys, privacy
