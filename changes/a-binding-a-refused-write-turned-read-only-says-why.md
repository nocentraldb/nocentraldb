---
type: breaking
tickets: [NOC-766]
components: [sdk-ts]
---
## Problem
A rich-text binding writes on its own, at a pause, a hide or a close. When the core refused such a write, the binding turned read-only without a reason, so an app could not tell the person why they could no longer type, for example because they were removed from the space or the document grew too large.

## Use
The status names the refusal's code:

```ts
body.onStatus((status) => {
  if (status.status === "readOnly" && status.reason === "notMember") {
    showBanner("You are no longer a member of this space.");
  }
});
```

## Migration
`ReadOnlyReason` is now `string`, not the literal `"richTextOtherAccount"` (Carsten, 2026-12-04, NOC-784), and a read-only status can carry a reason for a member of the space's creating account too. Code that took any `reason` to mean another account compares it with `"richTextOtherAccount"` instead:

```ts
if (status.status === "readOnly" && status.reason === "richTextOtherAccount") {
  // a member of another account, until a dependency update
}
```
