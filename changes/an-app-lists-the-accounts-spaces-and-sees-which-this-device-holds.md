---
type: feature
tickets: [NOC-1048]
components: [sdk-rust, sdk-ts]
---
## Problem
A new device of an account could not tell when it held every space the account belongs to. An app waited for the sync to go quiet and hoped that was enough.

## Use
`db.account.spaces()` lists the account's app spaces as the account space records them, each with `held`, plus `caughtUp` for the account space itself. Once `caughtUp` is true and every space is `held`, the device holds them all.

```ts
const stop = db.account.spaces().subscribe(({ spaces, caughtUp }) => {
  if (caughtUp && spaces.every((space) => space.held)) ready();
});
```

In Rust, `db.account().spaces()` gives `current()` and `subscribe()`, each an `AccountSpaceList { spaces, caught_up }` whose entries are `AccountSpace { id, held }`.
