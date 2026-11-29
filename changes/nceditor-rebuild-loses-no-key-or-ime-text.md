---
type: fix
tickets: [NOC-626, NOC-627]
components: [sdk-ts]
introduced: cycle
---
## Symptom
When another member's change brought a kind of node the editor lacks, `ncEditor` of `@nocentraldb/tiptap` could lose what the person typed while it rebuilt the editor: a key pressed just as the node arrived, or the last text of an IME composition. An app callback in `editorOptions` that threw during the rebuild left the person in the old editor, which no longer took input. A composition open longer than 2 s when such a node arrived was ended halfway, and in Chromium its text appeared twice.

## When
A key was lost when it landed in the moment between the node's arrival and the rebuild, which happens while typing on. The text of a composition was lost when the IME committed it in the same task as `compositionend`. The stuck editor came from any `editorOptions` callback, such as `onDestroy` or `onTransaction`, that threw while the editor was rebuilt. The doubled text came when the binding's 2 s wait for a composition ran out with the node in the pulled change.

## Cause
`ncEditor` rebuilt the editor one task after the content error, while TipTap already refused every edit; it told the binding that a composition ended before ProseMirror had read the composition's last change; and it let an app's exception stop the rebuild halfway. At the end of its 2 s wait, the binding applied the pulled change whatever it held, and the unknown node made the editor non-editable, which ends a composition.

## Fix
`ncEditor` rebuilds the editor before the next task, tells the binding that a composition ended one task after `compositionend`, and reports an exception from `onEditor` or an `editorOptions` callback with `reportError` instead of stopping. In a rebuild, the new editor calls the `editorOptions` callbacks before `onEditor` hands it over, so a callback takes the editor from its `props.editor`. At the end of its 2 s wait, the binding applies a pulled change only if it adds no node or mark the editor lacks, and otherwise holds it until `compositionend`; a change the editor can show still arrives within 2 s.
