---
type: fix
tickets: [NOC-1110]
introduced: 0.7.0
components: [sdk-rust, sdk-ts]
---
## Symptom
While a device uploaded stored files, it synced nothing else. Changes from other devices did not arrive, its other spaces did not push, and the space with the files did not push its own small changes either. With many files or a slow line this lasted as long as the whole upload took: about 17 minutes for 1 GB at 1 MB/s, about 2 hours at 150 KB/s.

## When
When a device had more stored files waiting in a space than go up at once, or when a single part took long on a slow line. This happened in the Rust SDK and in a browser.

## Cause
A session asked for every waiting file of a space and put all of their parts before it went back to its loop. Only there does it read what arrived and push other spaces.

## Fix
A session now uploads a space's files one wave at a time: it asks for files only until it has as many parts as go up at once (four, or one on a slow line), puts those, and goes back to its loop. There it reads what arrived and lets other spaces push before the next wave. A space whose files go up this way comes after the other spaces each time. The changes written before the first file that is not up yet go up between waves. A device is now silent for one wave at most: about 3.6 minutes at 150 KB/s and 34 seconds at 1 MB/s for four parts of 8 MiB, less for small files.
