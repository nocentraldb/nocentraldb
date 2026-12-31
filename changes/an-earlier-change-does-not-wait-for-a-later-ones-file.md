---
type: fix
tickets: [NOC-1097]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom

A change whose stored file had already gone up could stay unsynced while the file of a later change kept failing to upload. Other members saw the earlier change only once the later file went up, or after the app restarted.

## When

When a push began while both files waited, for example after a connection ended during the first file's upload, and the later file's parts then failed on the way.

## Cause

A push uploaded every stored file the space waited on, not only those of its own changes, and when one of them failed it sent no change at all.

## Fix

A push sends its changes in order up to the one before the first change that names a file not up yet. Later files go on uploading, with the same wait between attempts as before. A change still goes up only after its own file, and a change after one whose file waits still waits, since changes go up in order.
