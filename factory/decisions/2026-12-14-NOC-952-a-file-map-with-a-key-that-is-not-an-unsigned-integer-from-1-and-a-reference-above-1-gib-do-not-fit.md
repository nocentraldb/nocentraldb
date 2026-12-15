# 2026-12-14 · NOC-952 · A file's map with a key that is not an unsigned integer from 1 up, and a reference whose size is above 1 GiB, do not fit

- Decided by: pm, 2026-12-14, NOC-952, in the design review of the reference's format PR; the owner approves it with that PR, as every format change
- Why: RFC 0004 and RFC 0022 number the keys of an inline file's map and of a stored file's reference from 1, and say what a reader does with an unknown key from 5 or 6 up, but not with key 0, a text key or a negative key; and a stored file is at most 1 GiB, so a reference with a larger size names no file a member could have sealed. Both cores already read them so (the inline file since NOC-803, the reference in NOC-952); RFC 0004 now says so, so another implementation reads them alike.
- Instead of: key 0 or a text key as "may ignore" or "must understand", which would leave room for two readings of one value; a reference of any size, which a member could not open.
- Topics: rfc-0004, rfc-0022, files, format
