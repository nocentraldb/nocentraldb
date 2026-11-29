---
type: feature
tickets: [NOC-668, NOC-619]
components: [sdk-rust, sdk-ts]
---
## Problem

An ad-hoc copy cleared every reference field of a copied object and counted it in `clearedLinks`, even when the reference named another object copied in the same call. A sub-agent lost the relation between its copies, and an app had to write it again from `copies`.

## Use

`db.spaces.createAdHoc({ copy })` and `Spaces::create_ad_hoc` write a reference whose target is copied in the same call with the copy in the ad-hoc space, as a move does. A reference to an object that was not copied keeps naming the source, and is not counted in `clearedLinks`.

```ts
const { space, copies } = await db.spaces.createAdHoc({ copy: [task, project] });
const copy = await space.get(model.tasks, copies[0].copy);
copy.customer; // { space: space.id, id: copies[1].copy }
```
