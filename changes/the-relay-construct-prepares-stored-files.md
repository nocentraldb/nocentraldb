---
type: feature
tickets: [NOC-852]
components: [relay]
---
## Problem
A relay deployed with the construct had nowhere to keep the spaces' stored files.

## Use
The construct adds the table `ncdb-<stage>-files` and aborts uploads of stored files left unfinished for 7 days, and the function presigns the URLs of a stored file's parts and of a committed file. The relay serves stored files on AWS from a later release; deploy this one first.
