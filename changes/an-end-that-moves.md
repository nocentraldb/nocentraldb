---
type: feature
tickets: [NOC-623]
components: [core, sdk-rust, sdk-ts]
---
## Problem

A reference to an object that moved kept naming its old space, so a member that holds only the new space read it as not accessible, and nothing listed such references. An edge moved or copied into an ad-hoc space together with its ends kept an id its new ends did not derive, so creating the same pair there made a second edge.

## Use

List the references a space reads through the trace of a move, and follow them in one write:

```ts
const stale = await personal.references.throughTraces(); // [{ collection, id, field, now: { space, id } }]
const { ids } = await personal.references.follow(stale);
```

```rust
let stale = personal.references().through_traces().await?; // Vec<StaleReference>
let written = personal.references().follow(&stale).await?;
```

An end of an edge cannot change, so `follow` replaces the edge: it deletes it and creates the edge of the new ends with the edge's other fields, and `ids` gives the new edge's id. A reference that is not on the list as it is now is refused with `invalidValue`.

An edge moved with its ends gets the id its new ends derive in the new space, and the move's `ids` give it; the trace in the old space keeps the old id. An edge copied into an ad-hoc space gets the id its ends there derive, with its ends naming the copies when both ends were copied and the sources when neither was, so a later create of the pair finds it.
