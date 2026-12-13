---
type: feature
tickets: [NOC-973, NOC-958]
components: [core, sdk-rust, sdk-ts, relay]
---
## Problem
A space with a reader of another account, such as an app's helper, could not erase anyone. The reader cannot sign off an erasure, and the performer's own account could sign off only while every member belonged to it. Apps had to remove the reader before each erasure and add it back afterwards.

## Use
Nothing changes in the calls. An account other than the performer's now counts against "a space with one account" only if one of its members could sign off the erasure: a reader never counts, and a writer counts only while no account other than the performer's holds an admin. Beside readers of other accounts, the performer's own account signs off, and the erasure is provisional for 7 days, as in a space of one account:

```ts
const request = await db.erasureRequest(person);
const { signOffs } = await db.account.signOff(request); // a reader of another account no longer puts the space in notSigned
const erased = await db.erase(request, signOffs); // erased.shreds[0].provisional === true
```

Readers of other accounts see the provisional erasure while it waits out its 7 days. A space where another account holds an admin still needs that account's sign-off.
