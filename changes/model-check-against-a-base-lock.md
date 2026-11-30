---
type: feature
tickets: [NOC-704]
components: [cli, sdk-ts]
---
## Problem
CI could not check that a pull request's `model.lock.json` only adds to the base branch's lock: `ncdb model check` compares the lock with the schema, so apps ran `ncdb model build` over a copy of the base lock instead.

## Use
`ncdb model check --against <base lock> [<new lock>]` compares two locks and reads no schema. It passes when the new lock, the project's `model.lock.json` unless a second path names another, is an additive change of the base lock, by the rule `ncdb model build` applies, and exits with 1 when the change is refused or either lock is missing or cannot be read. `npx ncdb` does the same:

```sh
git show origin/main:model.lock.json > base.lock.json
npx ncdb model check --against base.lock.json
```
