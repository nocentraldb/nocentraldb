---
type: fix
tickets: [NOC-1060]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
A device kept connecting, connected for a moment and went offline again, in a loop, while the sync status showed no error. Nothing said why the session ended.

## When
Natively, in the Rust SDK and in apps on it such as a Tauri app, whenever a session ended for a reason the sync status does not report: a connection the relay or the network closed, an answer that did not come in time or could not be read, a transient relay error such as `unavailable`, or a local error of the database while syncing.

## Cause
The SDK reports in the sync status only an error that stops syncing; every other end of a session dropped its reason.

## Fix
Each such end now writes one line to standard error, `nocentraldb sync: session ended at <step>: <reason>`, with the step (such as `welcome`, `pull`, `push`, `upload`, `recv`), the relay's code, the close code of the connection, request ids, sizes or the text of the local error. It never holds a change, a key or other content. The sync status and the database format are unchanged. In a browser the line goes nowhere yet.
