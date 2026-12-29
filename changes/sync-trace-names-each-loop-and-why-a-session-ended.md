---
type: fix
tickets: [NOC-1060]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
A device kept connecting, connected for a moment and went offline again, in a loop, while the sync status showed no error. Nothing said why a session ended, or whether two sync loops ran for one database.

## When
Natively, in the Rust SDK and in apps on it such as a Tauri app, whenever a session ended for a reason the sync status does not report: a connection the relay or the network closed, an answer that did not come in time or could not be read, a transient relay error such as `unavailable`, or a local error of the database while syncing.

## Cause
The SDK reports in the sync status only an error that stops syncing; every other end of a session dropped its reason, and nothing showed how many sync loops a process ran.

## Fix
Run the app with the environment variable `NCDB_SYNC_TRACE=1` and the SDK writes to standard error what each sync loop does, under a number of its own in the process: `nocentraldb sync: loop 1 started`, `loop 1 connect`, `loop 1 connected as a device, at the relay epoch it knew` (or `at a relay epoch it did not know`, as on a first connection or after a relay restore, when the device pulls from the start and puts its person-key records again), `loop 1 session ended at <step>: <reason>`, `loop 1 paused`, `loop 1 stopped: the database closed`. The reason names the relay's code, the connection's close code, a request id, a size, the size and HTTP failure of a download, or the text of the local error. A line never holds a change, a key, a URL, the id of a member, a space or a person, or other content. Without the variable nothing is written. The sync status and the database format are unchanged. In a browser nothing is written yet.
