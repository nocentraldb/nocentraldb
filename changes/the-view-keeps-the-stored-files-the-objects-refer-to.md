---
type: internal
tickets: [NOC-853]
components: [core]
---
The view keeps each field of a live object that refers to a stored file, with the member who wrote it, in a table it fills anew on an open after a core that did not know the table folded; the view format version stays 2. Nothing reads it yet.
