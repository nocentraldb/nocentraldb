---
type: fix
tickets: [NOC-1106]
introduced: 0.7.0
components: [sdk-rust]
---
## Symptom
In a desktop or mobile app, a part of a stored file never went up on a slow line. It failed after 30 seconds, was tried again from its first byte, and failed again without end. The file stayed waiting, and the app was not told. Measured against a local relay, nothing went up below about 150 KB/s, and between 150 and 250 KB/s a part went up only after many tries.

## When
In the Rust SDK and the apps built on it, when the upload ran slower than about 150 KB/s for one part, or about 250 KB/s in all when four parts shared the line.

## Cause
Two causes:

- Each step of a part's upload had the same 30 seconds without progress as every other request. The system takes the first megabytes of a part into its socket buffer at once, and lets the app write again only once about a third of that has drained. The answer comes only after the rest has drained. So on a slow line, a write or the wait for the answer took longer than 30 seconds while the bytes were still moving.
- The upload URLs of a round are valid for 15 minutes. Once the line was slow and the parts went up one after the other, a later part could start on a URL that had nearly run out. It then sent all of its bytes only to be refused.

## Fix
- A part's writes, its flush and the wait for its answer may now each go 5 minutes without progress, as in a browser. Connecting and downloads keep 30 seconds.
- A later part of a round now starts only on a URL with at least 2 minutes left. Otherwise it goes up with a fresh URL in the next round, as in a browser. The first part of a round always starts.

A part of 7 MiB at 20 KB/s now goes up on the first try, in about 6 minutes. Four parts at 50 KB/s in all go up in their first round. Pausing sync or closing the database still ends a part at once.
