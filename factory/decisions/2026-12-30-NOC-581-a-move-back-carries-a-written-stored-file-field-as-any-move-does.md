# 2026-12-30 · NOC-581 · A move back carries a written stored-file field as any move does

- Decided by: pm, 2026-12-30, on NOC-581 (part 1, stored files alone and first); the RFC text stands once Carsten merges it
- Why: The space moved back into still holds an unchanged file under the same id, so the relay's `file-copy` copies and counts nothing for it, and the field is a basic value, which a move back already writes only when it differs from what that space read when the object left. A file set while the object was away is copied back like any moved file, and a device that released its copy loads it from that space's store. A move into a space that holds a live copy, as after two moves at once, carries its files the same way.
- Instead of: keeping `error.moveStoredFileBackLater` until a written rich-text field can move back too, which a person who moved a note with images to the wrong space could not undo.
- Topics: rfc-0016, rfc-0022, rfc-0009, moves, files
