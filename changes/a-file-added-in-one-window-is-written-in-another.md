---
type: fix
tickets: [NOC-1075]
introduced: cycle
components: [sdk-ts]
---
## Symptom

A write in one window of a desktop app, or in a tab after another tab took the database over, failed with `invalidValue` for a stored file that another window or the earlier core had added with `space.files.add`, and the person lost the image.

## When

Whenever a file was added in one session of a database and set by a write in another: a second window of a Tauri app on the same database, or a browser tab that gave its database up between the add and the write.

## Cause

The bridge knew the key of an added file only in the memory of the session that added it.

## Fix

The bridge finds a file that no write has set yet in its row of the device's database, which keeps its reference until a write sets it (NOC-1075). A file of another space is not found that way, and once a write set a personal file, the page's old value no longer names it after the person's shred.
