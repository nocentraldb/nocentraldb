---
type: internal
tickets: [NOC-1017]
components: [sdk-rust]
---
In a browser, a part of a stored file may take the time its presigned URL has left, less a margin, instead of 5 minutes, so that a slow line can finish a part. A later part of a round whose URL has too little time left waits for the next round and fresh URLs, which counts as no failure; the first part of a round always starts. A part's request is aborted when its time runs out, when the browser goes offline, and when the session drops it, so that an upload given up no longer competes with the next try. Natively nothing changes. Browsers kept no stored files before the browser's store of stored files, so no released version is affected.
