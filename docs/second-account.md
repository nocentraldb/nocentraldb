# Bringing a second account's data into the first

A person who sets up two devices before either one reaches your app's backend can end up with two accounts, and what they wrote on the second device lives in the second account. This guide shows how your app re-creates that data in the first account, and says what the re-created data loses. NoCentralDB offers no call that moves a space, or its objects, into another account as they are: the app writes them anew, as the owner decided ([decision](../factory/decisions/2026-12-04-NOC-721-an-app-re-creates-a-second-account-s-data-in-the-first.md)).

## The case

The first open of a database that is neither paired nor recovered creates an account ([RFC 0015, "Becoming a user"](rfc/0015-relay-admission.md#becoming-a-user)). Your backend admits accounts to the relay, and a device that is offline at signup works on: it creates its spaces locally, and admission and the first pushes happen at its next connection (same section).

So a person who sets up a laptop and a phone, one of them offline, gets one account on each. Your backend admits the first account that reaches it, the laptop's, and sends the phone to pairing, as it would any second device of the person. The relay accepts a space's first change only from an account it admits ([RFC 0007, "What the relay checks"](rfc/0007-relay.md#what-the-relay-checks)), so the phone's spaces never reach it: the relay answers `not_allowed`, the space keeps working on the phone, and `space.status` reports the refusal ([RFC 0009, "Spaces"](rfc/0009-sdk-api.md#spaces)). What the person wrote on the phone is only there.

Moving the phone's objects with `space.move` does not help: the phone would have to be a member of both spaces, and its rich-text writes into a space another account created are refused with `richTextOtherAccount` ([RFC 0013, "A member of another account"](rfc/0013-rich-text.md#a-member-of-another-account)).

## What the app does

1. It reads the second account's objects, rich text included, from the phone's database.
2. It pairs a new database, under a new `name`, into the first account.
3. It writes the objects anew into spaces of the first account.
4. It rewrites the references among the re-created objects to their new ids.

The example uses this model. Each collection has an index with `scope: "space"` that lists every object of a space, so that step 1 can read them all: a query only runs through a declared index, and an unset field is indexed too ([RFC 0009, "Queries and indexes"](rfc/0009-sdk-api.md#queries-and-indexes)).

```ts model.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  projects: nc.collection(
    { name: nc.string() },
    { indexes: { inSpace: nc.index(["name"], { scope: "space" }) } },
  ),
  tasks: nc.collection(
    {
      title: nc.string(),
      project: nc.link("projects"),
      customer: nc.ref("projects"),
      body: nc.richText(),
    },
    { indexes: { inSpace: nc.index(["title"], { scope: "space" }) } },
  ),
});
```

### 1. Read the second account's objects

The phone opens its database without a relay, reads each of its spaces page by page, and closes it again. Rich text reads as its Markdown ([RFC 0013, "Reading"](rfc/0013-rich-text.md#reading)). The example reads everything before it pairs, so only one database is open at a time.

```ts src/bring-over.ts
import { type Db, type Query, type Space, nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

/** Every object of `space` that `query`, on an index with `scope: "space"`, lists. */
async function all<T>(space: Space, query: Query<T>): Promise<T[]> {
  const items: T[] = [];
  let page = await space.find(query.take(1000));
  items.push(...page.items);
  while (page.hasMore && page.cursor !== undefined) {
    page = await space.find(query.take(1000).after(page.cursor));
    items.push(...page.items);
  }
  return items;
}

/** The objects of each of this database's spaces, as it reads them now. */
export async function readAll(old: Db) {
  const spaces = [];
  for (const entry of await old.spaces.list()) {
    if (entry.joining || entry.model !== "ours") continue;
    const space = await old.spaces.get(entry.id);
    spaces.push({
      id: space.id,
      projects: await all(space, model.projects.indexes.inSpace),
      tasks: await all(space, model.tasks.indexes.inSpace),
    });
  }
  return spaces;
}

export type OldSpaces = Awaited<ReturnType<typeof readAll>>;

/** Where an object of the second account was re-created. */
type NewPlace = { space: string; id: string };

/**
 * Writes the objects of `spaces` anew into `db`, which is paired into the
 * first account: one new space for each old one, then the links and
 * references among the new objects. Gives where each old object went.
 */
export async function writeAnew(db: Db, spaces: OldSpaces) {
  const placed = new Map<string, NewPlace>();
  const key = (space: string, id: string) => `${space}/${id}`;
  const created: { old: OldSpaces[number]; space: Space }[] = [];

  // First every object, so that every new id is known.
  for (const old of spaces) {
    const space = await db.spaces.create();
    await space.write((tx) => {
      for (const project of old.projects) {
        const id = tx.create(model.projects, { name: project.name ?? "" });
        placed.set(key(old.id, project.$id), { space: space.id, id });
      }
      for (const task of old.tasks) {
        const id = tx.create(model.tasks, {
          title: task.title ?? "",
          ...(task.body ? { body: nc.richText.fromMarkdown(task.body) } : {}),
        });
        placed.set(key(old.id, task.$id), { space: space.id, id });
      }
    });
    created.push({ old, space });
  }

  // Then the links and references, rewritten to the new ids. One whose
  // target was not re-created stays unset.
  for (const { old, space } of created) {
    await space.write((tx) => {
      for (const task of old.tasks) {
        const project = task.project && placed.get(key(old.id, task.project));
        const customer =
          task.customer &&
          placed.get(key(task.customer.space, task.customer.id));
        const id = placed.get(key(old.id, task.$id))?.id;
        if (id === undefined || (!project && !customer)) continue;
        tx.update(model.tasks, id, {
          ...(project ? { project: project.id } : {}),
          ...(customer ? { customer } : {}),
        });
      }
    });
  }
  return placed;
}
```

A read gives what the copy holds now, so some of the second account's data is not carried over:

- **Deleted objects** are not re-created: queries skip them ([RFC 0009, "Queries and indexes"](rfc/0009-sdk-api.md#queries-and-indexes)).
- **Conflicts** are not carried: a read gives each field's winning value, and the values it won over stay in the old log ([RFC 0009, "Conflicts, lost removals and link states"](rfc/0009-sdk-api.md#conflicts-lost-removals-and-link-states)).
- **Rich text** is re-created from its Markdown with `nc.richText.fromMarkdown`, the only way either SDK writes a first document ([RFC 0013, "The first content"](rfc/0013-rich-text.md#the-first-content)). The Rust SDK also reads a document as a tree, but neither SDK writes one from a tree. What Markdown does not show is lost: underline and highlight read as plain text, and attributes Markdown has no form for are dropped ([RFC 0013, "Reading"](rfc/0013-rich-text.md#reading)). A document with a node that Markdown shows as an HTML tag, such as a custom node, is refused with `invalidValue`, and the write writes nothing; the app has to turn such a node into Markdown itself or leave the document out.

### 2. Pair a new database into the first account

The phone's database holds the second account, so the app opens a new database for pairing, under a new `name`, and pairs it with a device of the first account, as any new device is paired ([RFC 0010, "Adding a device or an agent to an account"](rfc/0010-accounts.md#adding-a-device-or-an-agent-to-an-account)). The app shows the invitation as a QR code, and the laptop's answer comes back the same way ([Getting started in the browser](getting-started-browser.md) shows the screens).

```ts src/pair.ts
import { type Db, nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";
import { readAll, writeAnew } from "./bring-over.ts";

declare const lock: unknown;
declare const relay: string;
/** Shows `invitation` to the person and gives the answer the other device shows back. */
declare function exchange(invitation: string): Promise<string>;

/** On the phone: reads the second account, pairs a new database into the first and writes the data anew. */
export async function bringIntoFirstAccount(): Promise<Db> {
  const old = await nc.open({ model, lock, name: "notes" });
  const spaces = await readAll(old);
  await old.close();

  const db = await nc.open({
    model,
    lock,
    relay,
    name: "notes-2",
    pairing: "request",
  });
  const answer = await exchange(String(await db.invitation()));
  await db.account.completePairing(nc.pairingAnswer(answer));

  await writeAnew(db, spaces);
  return db;
}

/** On the laptop, a device of the first account, once the person confirmed the phone. */
export async function answer(laptop: Db, invitation: string): Promise<string> {
  const { answer } = await laptop.account.pair({
    kind: "device",
    invitation: nc.invitation(invitation),
  });
  return String(answer);
}
```

From now on the app opens `notes-2` on the phone, and must remember that name, since the old database stays where it is (see [The abandoned database](#the-abandoned-database)).

If the person has no device of the first account at hand, the database that waits to be paired takes the first account's recovery code instead: `nc.open({ model, lock, name: "notes-2", recover: words })` recovers the account onto it ([RFC 0010, "The recovery code"](rfc/0010-accounts.md#the-recovery-code)). That is possible since [NOC-710](https://linear.app/nocentraldb/issue/NOC-710) ([decision](../factory/decisions/2026-11-30-NOC-710-a-recovery-code-recovers-onto-a-database-waiting-to-be-paired.md)). The phone's old database holds an account, so it refuses the code with `invalidValue` and stays as it was.

### 3. Write the objects anew

`writeAnew` creates one space for each space of the second account. A database creates no space while it waits to be paired ([RFC 0009, "Errors"](rfc/0009-sdk-api.md#errors)); once the pairing completes, it creates spaces as a device of the first account, which needs no admission of its own, because the relay admits the account's identity, not the device ([RFC 0015, "Becoming a user"](rfc/0015-relay-admission.md#becoming-a-user)). A relay that admits the first account through an admission counts each new space against the admission's spaces ([RFC 0007, "What the relay checks"](rfc/0007-relay.md#what-the-relay-checks)). One space per old space keeps the old cut: who reads the new space is the phone alone, until the app adds members ([Cutting spaces](spaces-and-invitations.md#cut-by-who-reads)). The app can write into a space the first account already has instead: pairing adds the phone to every space where a device of the account is an admin ([RFC 0010, "Adding a device or an agent to an account"](rfc/0010-accounts.md#adding-a-device-or-an-agent-to-an-account)), and the app writes into it once `db.spaces.list()` lists it with `joining: false` ([RFC 0009, "Spaces"](rfc/0009-sdk-api.md#spaces)).

Each space is written in one `space.write`. A write above the relay's limit of 16 MiB is split into several changes ([Bursts of writes](bulk-import.md#a-write-above-16-mib-is-split-into-several-changes)), which [Bursts of writes](bulk-import.md) covers for larger imports.

### 4. Rewrite the references

The new objects have new ids, so the references among them must be rewritten by the app: a link reads as its target's object id, and a reference as `{ space, id }` ([RFC 0009, "Get by id"](rfc/0009-sdk-api.md#get-by-id)). `writeAnew` keeps where each old object went, and writes the links and references in a second pass, once every new id is known, since a reference may point into a space written later. A link or reference whose target was not re-created stays unset. Ids that your app keeps outside the database, such as in URLs or on your backend, it maps with the same table.

## What the re-created data loses

The re-created objects are new objects, written by the phone after the pairing. They keep the values the phone read, and lose:

- **Their ids.** Every object gets a new id, drawn on the device ([RFC 0002, "Object ids"](rfc/0002-change-and-log-format.md#object-ids)), and every space a new id, derived from its creator and a nonce ([RFC 0009, "Spaces"](rfc/0009-sdk-api.md#spaces)).
- **Their history.** The new spaces begin with the writes of `writeAnew`. The earlier changes, the values that lost a conflict, deleted objects and the rich text's deleted text stay in the old database's log.
- **Their authorship.** Each change names its author ([RFC 0002, "Author and author sequence"](rfc/0002-change-and-log-format.md#author-and-author-sequence)), and every re-created object, and every character of a re-created document, is written by the phone's new member ([RFC 0013, "Client ids name their author"](rfc/0013-rich-text.md#client-ids-name-their-author)). Who wrote what before stays only in the old log.

## The abandoned database

The phone's old database and its keys stay on the device. No call deletes a local database yet; [NOC-531](https://linear.app/nocentraldb/issue/NOC-531) adds one that deletes a closed database, its storage and its key. Until a release carries it, the app leaves the old database closed and opens the new name.

## Avoiding the case

The SDK cannot see your backend, so avoiding the case is the app's job: it creates the account only after the backend admits it. Before the first `nc.open` without `pairing` or `recover`, the app asks its backend whether the person already has an account, and if so opens the device with `pairing: "request"`. That does not work offline: a device that cannot reach the backend cannot ask, so an app that lets the person start offline creates the account there, and handles a second one with this guide ([decision](../factory/decisions/2026-12-04-NOC-721-an-app-re-creates-a-second-account-s-data-in-the-first.md)).

## Run the example

[scripts/sdk-browser/secondAccount.e2e.test.mjs](../scripts/sdk-browser/secondAccount.e2e.test.mjs) runs `readAll` and `writeAnew` from this page in Chromium against a local relay: a phone writes a project and a task with a link, a reference and rich text offline under its own account, pairs a new database into the laptop's account and writes them anew, and the relay accepts the new space. It builds the SDK and the relay first, which needs `moon run repo:wasm-runner` once:

```sh
node --test scripts/sdk-browser/secondAccount.e2e.test.mjs
```
