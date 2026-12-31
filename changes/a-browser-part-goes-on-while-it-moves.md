---
type: fix
tickets: [NOC-1017]
introduced: 0.8.0
components: [sdk-ts]
---
## Symptom
In a browser, a part of a stored file failed after a fixed time, 5 minutes against a self-hosted relay, however steadily its bytes moved. On a slow line it was tried again and again and never went up, and the space's later changes on that device waited behind it.

## When
In a browser, when a part of 8 MiB took longer than its time: below about 28 KB/s against a self-hosted relay, or with several parts sharing a slow line.

## Cause
A part went up through one `fetch`, which reports no upload progress, so it could only have a total time.

## Fix
A part now goes up through `XMLHttpRequest` and goes on as long as it makes progress. It fails only after 5 minutes without progress, between two of its upload events or from the last one to the answer. Going offline still ends it at once. A part of 8 MiB at 20 KB/s now goes up the first time, in about 6 minutes.
