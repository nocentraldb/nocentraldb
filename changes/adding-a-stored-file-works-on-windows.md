---
type: fix
tickets: [NOC-1085]
introduced: cycle
components: [core]
---
## Symptom

On Windows, adding a stored file failed with `storageFailed` ("Access is denied"), and so did a download of one when it finished; a Windows app could neither add nor load a stored file.

## When

Every add of a stored file and every finished download, in a native or Tauri app on Windows. macOS and Linux were not affected.

## Cause

Before it names a file, the store flushes it to disk, and it did so through a handle opened only for reading. Windows lets only a handle opened for writing flush a file.

## Fix

The store opens the file for writing before it flushes it. Nothing else changes, on Windows or elsewhere.
