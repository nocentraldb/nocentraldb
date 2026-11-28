# 2026-11-28 · NOC-617 · The rich-text binding writes back the deletions of empty mark pairs that Yjs cleans up on a pull, and its undo leaves them alone

- Decided by: Carsten (2026-11-28, NOC-617)
- Why: for the convergence of formatting. When a pull deletes all the text between two format marks, Yjs deletes the empty pair in the editor's Y.Doc only. The core keeps it, so text placed later between the marks would read formatted in the core and plain in the editor. Written back, the deletions reach every copy. They delete only marks that hold no text, and several editors writing the same deletion is harmless. This is the one exception to the rule that rendering, or applying what others wrote, never writes (NOC-557). The binding's UndoManager does not capture the cleanup, since nobody made it (NOC-621).
- Instead of: the core deleting empty mark pairs in its fold the way Yjs does, which changes RFC 0013's merge rule and makes the core imitate Yjs; or accepting that copies may show different formatting for the same text.
- Topics: rich-text, rfc-0013, editor-binding, convergence
