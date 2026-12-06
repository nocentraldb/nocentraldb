---
type: feature
tickets: [NOC-827]
components: [core, sdk-rust, sdk-ts]
---
## Problem
An app or an agent that derives a result from objects, such as a summary of a few notes, could not tell later whether the result still covers every change of its inputs, or whether two results each miss changes the other saw.

## Use
Take the version of the inputs, store it with the result, and compare it with the version the inputs have now:

```ts
const covers = await project.version([noteA, noteB]);
await project.write((tx) => tx.create(model.summaries, { text, covers }));

// later, on this member or another one
const now = await project.version([noteA, noteB]);
await project.compare(summary.covers, now); // "before": the notes changed since
```

`compare` answers `"before"`, `"after"`, `"equal"`, `"concurrent"` or `"unknown"`, when this copy does not hold the changes to tell yet. In Rust, `Space::version(&ids)` gives a `Version` whose text is the same, and `Space::compare(&a, &b)` an `Order`. A version covers the objects named, not those they link, and the changes this copy holds.
