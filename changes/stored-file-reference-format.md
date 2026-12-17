---
type: internal
tickets: [NOC-952]
components: [core]
---
The core encodes and reads the reference a stored file's field holds, a CBOR map of the file id, the file key, the size, the media type and an optional name (RFC 0022, "How a field refers to a stored file"); no field type uses it yet.
