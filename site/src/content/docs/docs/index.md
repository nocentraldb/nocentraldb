---

title: Getting started
description: What NoCentralDB 0.5 does, and the guides that build a first app on it.
---

:::note[Release 0.5 is a pre-release]
NoCentralDB 0.5 is the fifth planned release, and names and formats can still change before 1.0. This page says what 0.5 does and what it does not do yet.
:::

## What 0.5 does

- **The Rust SDK,** the crate `nocentraldb`: spaces, members and invitations; sync through a relay, and island mode; accounts, with pairing, a recovery code and removing a device; erasure of a person; ad-hoc spaces for sub-agents, which `members.list()` lists under the agent that started them; moving objects to another space; rich text, which agents edit by quoting it.
- **The TypeScript SDK in the browser,** the package `@nocentraldb/sdk`: the same calls. It runs in Chromium, Firefox and Safari, and several tabs of an app share one database. `@nocentraldb/tiptap` puts a TipTap editor on a rich-text field; when the editor cannot store what was typed, it keeps the edits and says why.
- **Tauri apps,** with the plugin `tauri-plugin-nocentraldb`: the core runs natively in the app's Rust process, on native SQLite and the platform keystore, on Linux, macOS and Windows. The page opens the database with `core: tauri()`, and all windows of the app share one database per name.
- **Pairing through the relay.** A new device pairs with one scan or with none: it sends a request to the account with `db.account.requestPairing`, or waits for an answer with `db.account.waitForPairing` while the app shows its invitation as a QR code, and a device of the account answers through the relay. The fingerprint also comes as 32 words, and a database waiting to be paired can be recovered with the recovery code instead.
- **Files in a field.** `nc.file({ inline: true })` declares a field that holds one file of up to 256 KiB. The file is in the space's log, so every member holds it and reads it offline. It merges as a basic value, so the last writer wins, and it can be personal.
- **The causal version of objects.** `space.version(ids)` gives the version of the objects you name, to store with a result derived from them, and `space.compare(a, b)` tells later whether they changed since.
- **Proving that an app acts for an account.** A device of the account signs bytes the app chooses, such as a challenge from its backend, with `db.account.sign`, and anyone who knows the account's identity checks it with `nc.verifyAccountSignature`, without a database.
- **Databases in memory for browser tests.** `inMemory: true` opens a throwaway database in memory, with no OPFS; several can be open at once, and each syncs with a relay as usual.
- **Deleting a database.** `nc.deleteDatabase` deletes a closed database with its keys, and refuses while it holds changes no relay confirmed, unless the app accepts that they are lost.
- **The relay,** locally on SQLite (`ncdb-relay`) or serverless on AWS, with DynamoDB and S3. Both keep each account's pairing mailbox.
- **`ncdb model build`,** which turns the model you write in TypeScript into `model.lock.json`, and `ncdb model check --against`, which checks in CI that a lock only adds to the base branch's lock. It comes with `@nocentraldb/sdk` (`npx ncdb`) and from crates.io.

## What it does not do yet

- **Node.js and native mobile apps.** The TypeScript SDK runs in a browser and in a Tauri app's page; on a server or in an agent, use the Rust SDK. The Tauri plugin does not run on Android or iOS yet.
- **Stored files.** A file field holds only inline files of up to 256 KiB; `nc.file()` without `inline: true` declares a stored file, which is not built yet, and `ncdb model build` refuses it.
- **Streams.** Their field type is reserved in the schema and waits for its RFC.
- **Work orders.** Clean-up and maintenance jobs that one member does and another member checks: a second device for a job that can be undone, a second account for one that cannot. The main one is compaction, which moves old history into a signed, encrypted archive so a space's log stays small. 0.5 runs none of them. Erasing a person, which also needs a second account's sign-off, works in 0.5 through its own path, in both SDKs ([Erasing a person](/docs/concepts/erasure/)).
- **Private windows.** A private window of Firefox or Safari has no origin private file system (OPFS), so `nc.open` refuses with `storageUnavailable`. In Chromium's private window the database is deleted when the window closes.
- **A frozen tab in Safari.** On a phone, Safari can freeze a hidden tab before it gives the database's storage back. The visible tab's writes then wait until that tab runs again, and `db.durability` reports `waitingForTab`.

## Start with a guide

The guides for the Rust SDK and the browser build your first app inside a clone of the repository, with `ncdb` and the Rust SDK from the clone. Each starts with one database and ends with members syncing through a relay:

- [Getting started with the Rust SDK](/docs/guides/rust/), with [apps/tasks-rust](https://github.com/nocentraldb/nocentraldb/blob/main/apps/tasks-rust/README.md) as the finished app.
- [Getting started in the browser](/docs/guides/browser/), with [apps/tasks-ts](https://github.com/nocentraldb/nocentraldb/blob/main/apps/tasks-ts/README.md) as the finished page.

[Getting started in a Tauri app](/docs/guides/tauri/) goes from an empty Tauri app to a first write that syncs through a relay.

The beta of the TypeScript SDK is on npm, and the Rust SDK and `ncdb` are on crates.io:

```sh
npm install @nocentraldb/sdk@beta
cargo add nocentraldb@0.5.0-beta.2
cargo install ncdb --version 0.5.0-beta.2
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
