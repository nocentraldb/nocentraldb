---

title: Getting started
description: What NoCentralDB is for, and a first database to install, set up, write to and query.
---

NoCentralDB is a local-first database for apps where people and agents work on the same data. Every member, a person's device or an agent, keeps a full copy of the spaces it belongs to, under its own keys, and reads and writes it without waiting for the network. Members exchange their changes through a relay that stores and forwards them encrypted and cannot read them.

## Install

For a web app, install the TypeScript SDK from npm. It brings the command-line tool `ncdb` with it:

```sh
npm install @nocentraldb/sdk@beta
```

For a native app, a server or an agent, add the Rust SDK, and install `ncdb` from crates.io:

```sh
cargo add nocentraldb@0.5.0-beta.2
cargo install ncdb --version 0.5.0-beta.2
```

## Set up a database

Describe your data once, in a TypeScript module `model.ts`. Every query runs through an index the model declares:

```ts model.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "in_progress", "done"]),
      priority: nc.int(),
    },
    {
      indexes: {
        byStatusPriority: nc.index({ where: ["status"], orderBy: ["priority"] }),
      },
    },
  ),
});
```

Build `model.lock.json` from it, in the folder that holds `model.ts`. The core and both SDKs read the lock, and the build refuses a change that clients on the previous lock could not keep. The app's `package.json` needs `"type": "module"`:

```sh
npx ncdb model build
```

Open the database with the model and the lock. On its first open it creates this member's keys; the SDK keeps them, so your code never handles one:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "./model";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock });
```

## Write records

Records live in a space, the unit of sharing. One `write` is one signed, encrypted change, and it resolves once the change is in the local copy:

```ts
const project = await db.spaces.create();

await project.write((tx) => {
  tx.create(model.tasks, {
    title: "Write the README",
    status: "open",
    priority: 1,
  });
  tx.create(model.tasks, {
    title: "Ship the beta",
    status: "open",
    priority: 2,
  });
});
```

## Query them

A query names a declared index and returns a page in the index's order, with a cursor for the next page. A subscription calls you again whenever a change may alter the page:

```ts
const open = model.tasks.indexes.byStatusPriority.where("open").take(50);

const page = await db.find(open);
for (const task of page.items) console.log(task.priority, task.title);

const stop = db.subscribe(open, (fresh) => console.log(fresh.items.length));
```

Neither waits for the network. To sync with other members, pass the relay's URL to `nc.open`, as `relay: "wss://relay.example.com"`; without it, the database stays on this device.

## Go further

- [How NoCentralDB works](/docs/how-it-works/) builds a larger model, with several collections, links, references and personal fields, and the decisions you make on the way.
- [Spaces and invitations](/docs/guides/spaces-and-invitations/) adds your own devices and agents, and shares the same spaces or only selected ones with other people.
- [Set up a relay](/docs/relay-setup/) runs one locally and on AWS.
- [Copies and convergence](/docs/concepts/convergence/) follows a change from the write through the relay to the other members, and how concurrent changes merge.
- The guides build a whole app: [in Rust](/docs/guides/rust/), [in the browser](/docs/guides/browser/) and [in a Tauri app](/docs/guides/tauri/).
- [Not built yet](/docs/not-built-yet/) lists what is still to come.
