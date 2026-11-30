---
type: feature
tickets: [NOC-643]
components: [sdk-rust]
---
## Problem
In Rust, a page of an index through a reference gave the referencing objects without their targets, which TypeScript reads under `$targets`. An app that listed a person's filings by their project's priority had to read each project again.

## Use
Each object of such a page names the target of each reference its index reads through:

```rust
let page = db.find(db.index("projectAreas", "active")?.where_eq([area, "active".into()])).await?;
let project = page.items[0].target("project"); // Option<&Object>, the project as space.get reads it
```

`target` is `None` for any other reference and for an object read by id or through another index.
