---
type: feature
tickets: [NOC-810]
components: [sdk-ts]
---
## Problem

An app's tests in a browser could open a database only on OPFS. A fresh database cost about 270 ms to open, and a second one could not be open at the same time, so test suites spent most of their time opening databases.

## Use

Open a throwaway database in memory, as in Node.js. It needs no OPFS, takes no `name`, and is gone with its keys when it closes or its tab goes. Several can be open at once, each a member of its own, and each writes, reads and syncs with a relay as usual. `db.durability.current().storage` reads `"temporary"`. Use it for tests only: every change no relay confirmed is lost when it goes.

```ts
const db = await nc.open({ model, lock, inMemory: true, relay: "ws://localhost:7700" });
```
