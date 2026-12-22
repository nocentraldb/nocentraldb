---
type: feature
tickets: [NOC-954]
components: [sdk-rust]
---
## Problem
`space.move_objects` refused every object that held a stored file, so an app could not move a document with its original images to another space.

## Use
`space.move_objects(&objects, &destination).await` now moves an object with its stored files: the relay copies each file into the new space's store first, uploading one whose upload is still open, and a device that holds a file keeps a copy of its own there. When the relay refuses a copy for the new space's quota the move fails with `fileQuota`, when the member may not use one of the spaces with `notAllowed`, and when the relay is out of reach with `unavailable`; nothing of the move is written then.
