---

type: feature
tickets: [NOC-570]
components: [core, sdk-ts, sdk-rust, cli]
---

## Problem

An app could not sort or filter objects by a field of the object a reference names. A person's private filing of a shared project could not be listed by the project's state or priority: the app read every filing and every project, and sorted in memory.

## Use

Name a field of the referenced object as `reference.field` in `where` or `orderBy`. A query fixes it with a value of the target's type, and each item carries the target under `$targets`:

```ts
projectAreas: nc.edge({ project: "projects", area: "areas" }, {}, {
  indexes: {
    active: nc.index({ where: ["area", "project.state"], orderBy: ["-project.priority"] }),
  },
}),

const page = await db.find(model.projectAreas.indexes.active.where(area, "active").take(100));
page.items[0].$targets.project; // the project, as space.get reads it
```

Such an index holds only the filings whose project this member can read, so two members of one space can find different rows. A change to a project in its own space updates the index and re-runs its subscriptions. In Rust, a page through such an index gives the filings; the targets are not yet part of its page.
