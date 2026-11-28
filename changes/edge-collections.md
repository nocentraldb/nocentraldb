---
type: feature
tickets: [NOC-569]
components: [core, sdk-rust, sdk-ts, cli]
---
## Problem

A many-to-many relation, such as a project filed under several areas, was a collection the app built by hand: two reference fields, two indexes, and nothing that kept two devices from filing one project under one area twice.

## Use

Declare it with `nc.edge(ends, fields, options)`. Each end is an `nc.ref` field of its name, which may live in the edge's own space or in another; `fields` and `options` are those of `nc.collection`. The build adds one index per end, `by` and the end's name:

```ts
projectAreas: nc.edge(
  { project: "projects", area: "areas" },
  { note: nc.string() },
),
  await personal.create(model.projectAreas, { project, area });
const filings = await db.find(
  model.projectAreas.indexes.byArea.where(area).take(50),
);
```

An edge's id derives from its ends, so creating it again finds the same edge: the write changes only the fields that differ, and restores the edge when it was deleted. Two devices that create one edge offline hold one edge after sync. An update of an end is refused with `notAllowed`; create the edge of the new pair instead. Nothing deletes an edge when an end is deleted, and the end's index keeps it.

In TypeScript, create an edge with `space.create`, which gives its id in `ids`; `tx.create` of an edge inside `space.write` is refused with `notSupported` for now. In Rust, `tx.create` returns the edge's id. A later model may not turn a collection into an edge, an edge into a collection, or change an edge's ends.
