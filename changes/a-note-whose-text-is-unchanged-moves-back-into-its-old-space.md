---
type: feature
tickets: [NOC-581]
components: [core, sdk-rust, sdk-ts]
---
## Problem

An object with a written rich-text field could not be moved back into a space it had been moved out of: the move was refused with `notAllowed` and the text `moveRichTextBackLater`. A person who moved a note to the wrong space with one click could not put it back.

## Use

Move it back as any object moves: `space.move([note], oldSpace)` in TypeScript, `space.move_objects(&[note], &old_space).await` in Rust. While the note's text is unchanged since the move, with the same paragraphs, text, marks and attributes, the move goes through and writes no new version of the document: the old space reads its own document again, with who wrote which part. A note whose text changed since the move is still refused with `moveRichTextBackLater`, and so is a move into a space that holds a second live copy after two moves at once.
