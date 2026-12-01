---

title: Getting started
description: What NoCentralDB 0.2 does, and the two guides that build a first app on it.
---

:::note[Release 0.2 is a pre-release]
NoCentralDB 0.2 is the second planned release, and names and formats can still change before 1.0. This page says what 0.2 does and what it does not do yet.
:::

## What 0.2 does

- **The Rust SDK,** the crate `nocentraldb`: spaces, members and invitations; sync through a relay, and island mode; accounts, with pairing, a recovery code and removing a device; erasure of a person; ad-hoc spaces for sub-agents; moving objects to another space; rich text, which agents edit by quoting it.
- **The TypeScript SDK in the browser,** the package `@nocentraldb/sdk`: the same calls. It runs in Chromium, Firefox and Safari, and several tabs of an app share one database. `@nocentraldb/tiptap` puts a TipTap editor on a rich-text field.
- **The relay,** locally on SQLite (`ncdb-relay`) or serverless on AWS, with DynamoDB and S3.
- **`ncdb model build`,** which turns the model you write in TypeScript into `model.lock.json`. It comes with `@nocentraldb/sdk` (`npx ncdb`) and from crates.io.

## What it does not do yet

- **Node.js and native mobile apps.** The TypeScript SDK runs in a browser only; on a server or in an agent, use the Rust SDK.
- **Streams.** Their field type is reserved in the schema and waits for its RFC.
- **Work orders.** Clean-up and maintenance jobs that one member does and another member checks: a second device for a job that can be undone, a second account for one that cannot. The main one is compaction, which moves old history into a signed, encrypted archive so a space's log stays small. 0.2 runs none of them. Erasing a person, which also needs a second account's sign-off, works in 0.2 through its own path, in both SDKs ([Erasing a person](/docs/concepts/erasure/)).
- **Private windows.** A private window of Firefox or Safari has no origin private file system (OPFS), so `nc.open` refuses with `storageUnavailable`. In Chromium's private window the database is deleted when the window closes.
- **A frozen tab in Safari.** On a phone, Safari can freeze a hidden tab before it gives the database's storage back. The visible tab's writes then wait until that tab runs again, and `db.durability` reports `waitingForTab`.

## Start with a guide

In 0.2 the guides build your first app inside a clone of the repository, with `ncdb` and the Rust SDK from the clone. Each guide starts with one database and ends with members syncing through a relay:

- [Getting started with the Rust SDK](/docs/guides/rust/), with [apps/tasks-rust](https://github.com/nocentraldb/nocentraldb/blob/main/apps/tasks-rust/README.md) as the finished app.
- [Getting started in the browser](/docs/guides/browser/), with [apps/tasks-ts](https://github.com/nocentraldb/nocentraldb/blob/main/apps/tasks-ts/README.md) as the finished page.

The beta of the TypeScript SDK is on npm, and the Rust SDK and `ncdb` are on crates.io:

```sh
npm install @nocentraldb/sdk@beta
cargo add nocentraldb@0.2.0-beta.2
cargo install ncdb --version 0.2.0-beta.2
```

## A first look at the code

You describe the model once, in TypeScript:

```ts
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

`ncdb model build` turns it into `model.lock.json`, which the core and both SDKs read. Then you open a database and write:

```ts
const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, relay: "wss://relay.example.com" });
const project = await db.spaces.create();

await project.write((tx) => {
  tx.create(model.tasks, {
    title: "Write the README",
    status: "open",
    priority: 1,
  });
});
```

A `write` resolves once the change is in the local log and the view, before the relay has it. Read on in [Concepts](/docs/concepts/spaces/), and see [Browser apps and durability](/docs/browser-durability/) for what a browser copy keeps.
