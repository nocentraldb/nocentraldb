---
type: feature
tickets: [NOC-476]
components: [sdk-ts]
---
## Problem
An app in the browser could not move an object, such as a note, to another space. To share one note alone, it had to copy the note into a new space and delete the original, which gave the note a new id and left every link to it pointing at a deleted object.

## Use
`space.move(objects, destination)` takes objects the SDK read and keeps their ids. It writes the new space first, then the old space, which keeps a trace of each object:

```ts
const moved = await personal.move([note], shared);
moved.notice;       // { code: "objectMoved", text }
moved.ids;          // the moved ids, in the order given
moved.clearedLinks; // links to objects left behind, cleared in the new space
moved.conflicts;    // [{ id, field }]: the fields whose conflict the move resolved

await personal.get(model.notes, note.$id); // the trace: { $id, $space, $deleted, $moved: { space } }, no fields
await personal.update(model.notes, note.$id, { title: "x" }); // refused with `moved`
```

The move does not take back what the members of the old space received: they keep the history and the state at the move. The notice says so.
