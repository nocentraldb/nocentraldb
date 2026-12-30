---
type: feature
tickets: [NOC-581]
components: [sdk-rust, sdk-ts]
---
## Problem

An object with a written stored-file field could not be moved back into a space it had been moved out of: the move was refused with `notAllowed` and the text `moveStoredFileBackLater`. A person who moved a note with an image to the wrong space could not undo it.

## Use

Move it back as any object moves: `space.move([note], oldSpace)` in TypeScript, `space.move_objects(&[note], &old_space).await` in Rust. The old space reads the object again with its file, and an unchanged file needs no new copy at the relay, since the old space's store still holds it. A file set while the object was away is copied back like any moved file, and a device that released its copy loads the file from the old space's store when it opens it. A written rich-text field still keeps such a move refused, with `moveRichTextBackLater`.
