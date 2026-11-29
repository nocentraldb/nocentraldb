---

type: fix
tickets: [NOC-621, NOC-617]
components: [sdk-ts]
introduced: cycle
---

## Symptom

In an open rich-text editor, an undo right after another member deleted a whole formatted run, such as a bold word, could bring back an invisible format mark along with taking back the person's own edit, and write that mark as a change.

## When

The person had edited shortly before the change that deleted the whole run arrived.

## Cause

When a change leaves an empty pair of format marks, Yjs deletes the pair in the editor's document. The binding writes that deletion back, for the convergence of formatting, but its undo also counted it as the person's edit.

## Fix

The binding's undo leaves that deletion alone. The binding still writes back exactly the deletions of empty mark pairs, and nothing else of what others wrote.
