---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
## Problem

In a browser, the Rust SDK had no store for stored files: adding, keeping, reading or saving one failed with `storageUnavailable`, so a web app could not hold an image's original on the device.

## Use

Nothing changes in the API. A browser database keeps its stored files in the hidden OPFS folder `.nocentraldb-files/<name>`, as a native database keeps them beside its file: `space.files.add`, `keep`, `open`, reading, `save` and `release` work in a browser as natively; they were tested in Chromium, Firefox and WebKit. Opening the database lists nothing; what a closed or killed tab left behind is tidied in the background after the first file call. A full quota fails with `storageFull`.
