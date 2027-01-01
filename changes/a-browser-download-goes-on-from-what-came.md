---
type: internal
tickets: [NOC-853]
components: [sdk-rust, sdk-ts]
---
A browser hands a stored file's download to the store chunk by chunk as it arrives, as the native client does, so a download that breaks off goes on from its `.part` instead of from its first byte, and a body nobody reads any longer is cancelled. Browsers kept no stored files before the browser's store of stored files, so no released version is affected.
