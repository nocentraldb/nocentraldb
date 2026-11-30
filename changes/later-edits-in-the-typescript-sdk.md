---
type: feature
tickets: [NOC-476]
components: [sdk-ts]
---
## Problem
After a move in the browser, an app could not see the edits that reached the old space from a device that had not seen the move, nor carry them over into the new space. It could not find an object two devices moved to two spaces at once, and `space.move` did not say which fields held a conflict the move resolved. A read of the moved object gave only `$id` and `$moved`, unlike every other read.

## Use
`space.moves` reads what happened to the objects moved out of a space:

```ts
const later = await personal.moves.laterEdits();
// [{ id, space, edits: [{ id, change, position, kind: "set", field: "title", value: "offline" }] }]
await personal.moves.carryOver(later[0].edits); // one write in the new space: { change, ids }

await personal.moves.conflicts(); // [{ id, space, lost: [spaceId] }]: two moves at once

const moved = await personal.move([note], shared);
moved.conflicts; // [{ id, field }]: the fields whose conflict the move resolved

await personal.get(model.notes, note.$id); // { $id, $space, $deleted, $moved: { space } }, no fields
```

A later edit is flat on its `kind`: `"set"`, `"add"`, `"remove"`, `"delete"`, `"restore"`, or `"other"` for one the SDK cannot write again, which `carryOver` refuses with `notAllowed`. Every read's type gains an optional `$moved`.
