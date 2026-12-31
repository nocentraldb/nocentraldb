---
type: fix
tickets: [NOC-1106]
introduced: 0.7.0
components: [sdk-rust]
---
## Symptom
On a desktop or mobile app, a part of a stored file never went up on a slow line. It failed after 30 seconds, was tried again from its first byte, and failed again without end; the file stayed waiting and the app was not told. Measured against a local relay, nothing went up below about 150 KB/s, and between 150 and 250 KB/s only after many tries.

## When
In the Rust SDK and the apps built on it, when the upload was slower than about 150 KB/s for one part, or about 250 KB/s in all when four parts shared the line.

## Cause
Each step of a part's put had the 30 seconds without progress of every other request. The system takes the first megabytes of a part into the socket's buffer at once, wakes the writer only once about a third of that drained, and the answer comes only after the rest drained, so on a slow line a write or the wait for the answer took longer than 30 seconds while the bytes still moved.

## Fix
A part's writes, its flush and the wait for its answer may now each go 5 minutes without progress, as a part in a browser does. Connecting and downloads keep 30 seconds. A part of 7 MiB at 20 KB/s now goes up the first time, in about 6 minutes, and four parts at 50 KB/s in all in their first round. Pausing sync or closing the database still ends a part at once.
