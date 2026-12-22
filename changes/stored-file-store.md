---
type: internal
tickets: [NOC-953]
components: [core]
---
The core keeps a member's stored files: it seals a file of up to 1 GiB as it reads it, checks a download chunk by chunk and resumes it, opens a file chunk by chunk, and serves an upload's parts (RFC 0022, "On a member"); no SDK uses it yet. New core texts, not shown to a developer today: `core.fileSealLength`, `core.fileNotLocal` and `core.fileAddLength`.
