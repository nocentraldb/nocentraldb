# Getting started with the TypeScript SDK in the browser

This guide builds a small task list on NoCentralDB's TypeScript SDK, the package `@nocentraldb/sdk`, in a web page. You start with one database in one browser. Then you open the page in a second tab, sync through a relay that cannot read your data, and add a second member to a space.

NoCentralDB 0.5 is a pre-release: this guide uses only what 0.5 ships, and names and formats can still change before 1.0. Every TypeScript snippet below is type-checked against the SDK in the repository's gates, so the guide cannot drift from the SDK's API.

For a finished page that does the first half of this, see [apps/tasks-ts](../apps/tasks-ts/README.md). [RFC 0009](rfc/0009-sdk-api.md) describes every call. The Rust SDK has [a guide of its own](getting-started.md).

## What you need

- Rust, as `rust-toolchain.toml` pins it, to compile the SDK's core to WebAssembly. `rustup` installs it on the first `cargo` call.
- Node.js 24 or later and pnpm.
- A browser with the origin private file system (OPFS), Web Locks and `BroadcastChannel`. Current Chromium, Firefox and Safari have them. The repository runs the SDK's browser tests in Playwright's builds of Chromium, Firefox and WebKit, in a normal window, and the owner handover in a private window too; Playwright's WebKit is not Safari. Only what an engine cannot do is skipped there, with the reason in the test: the tests of a Chromium private window, since Firefox and WebKit have no OPFS in a private window, one test with a real IME, which Playwright drives only in Chromium, and the way out of a database whose keys are gone, since in WebKit its `nc.deleteDatabase` does not finish yet (NOC-964).
- A clone of this repository. In 0.5 you build your app inside it, in a folder under `apps/`, as [apps/tasks-ts](../apps/tasks-ts/README.md) does: `ncdb`, which builds the lock, comes from the clone, and the app's build compiles the SDK from it. The SDK's pre-releases are also on npm, as [Getting started](https://nocentraldb.io/docs/) shows, and carry `ncdb`. Run every command below from the clone's root.

## 1. Make the app

Make a folder `apps/my-tasks` and take the build and the local server from the example app. They find the SDK and the app's files relative to their own folder:

```sh
mkdir -p apps/my-tasks/src
cp apps/tasks-ts/build.mjs apps/tasks-ts/server.mjs \
  apps/tasks-ts/tsconfig.json apps/tasks-ts/tsconfig.build.json apps/my-tasks/
```

The clone's Cargo workspace takes every folder under `apps/` as a crate, so add the app to the `exclude` list of the root `Cargo.toml`, beside the example app, or every `cargo` command in the clone fails:

```toml
exclude = ["apps/tasks-ts", "apps/my-tasks"]
```

`build.mjs` builds the SDK, its core compiled to WebAssembly included, and then compiles `model.ts` and `src/` with `tsc` into `dist/`. `server.mjs` serves the page on `http://localhost:8336/`. A browser grants OPFS only to a secure context, and `localhost` is one.

The app's `package.json` takes the SDK from the clone:

```json
{
  "name": "my-tasks",
  "private": true,
  "type": "module",
  "dependencies": { "@nocentraldb/sdk": "workspace:*" }
}
```

Its `index.html` maps the package's name to the SDK's build output, which the server serves under `/sdk/`, so the page needs no bundler:

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>My tasks</title>
<script type="importmap">
  { "imports": { "@nocentraldb/sdk": "/sdk/index.js" } }
</script>
<script type="module" src="/dist/src/app.js"></script>
<body>
  <ul id="open"></ul>
</body>
</html>
```

With a bundler such as Vite, you import `@nocentraldb/sdk` as any package instead. The SDK finds its worker and its WebAssembly module next to its own module, so the app passes no URL for them.

## 2. Write the model and build its lock

You write the schema once, in TypeScript, in `apps/my-tasks/model.ts`. This one has one collection, `tasks`, with a title and a status, and one index, `byStatus`, that reads the tasks of one status in title order:

```ts model.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
    },
    {
      indexes: {
        byStatus: nc.index({ where: ["status"], orderBy: ["title"] }),
      },
    },
  ),
});
```

The model gives your code its types and its handles, such as `model.tasks`. The rules the database keeps come from `model.lock.json`, which `ncdb model build` writes from the model. Install the packages and build the SDK's TypeScript once, then build the lock in the app's folder:

```sh
pnpm install
node packages/sdk/build.mjs --ts-only
cd apps/my-tasks && cargo run -q -p ncdb -- model build && cd ../..
```

Commit `model.lock.json` with your code. Build it again after every change to the schema. The build refuses a change that browsers on the old lock could not keep, such as renaming a field.

### `ncdb` through npm

Outside a clone of the repository, `@nocentraldb/sdk` brings `ncdb` with it, so your app needs no Rust toolchain. In the app's folder, with the SDK installed:

```sh
npx ncdb model build
npx ncdb model check
```

`npx ncdb` runs the same code as the `ncdb` that `cargo install ncdb` installs, compiled to WebAssembly, so it reads the same options, writes the same lock and says the same. Like that `ncdb`, it runs the schema with Node.js 24 or later, here the Node.js that runs `npx`. The schema module must load as an ES module: give the app's `package.json` `"type": "module"`. The SDK's alphas, betas and releases carry the bin from 0.2 on. `ncdb model check` fits a CI step: it fails when the lock is missing or out of date. To hold a pull request's lock against the base branch's, write the base branch's lock to a file and run `npx ncdb model check --against <that file>`: it reads no schema, passes when the project's lock is an additive change of it, and fails, exiting with 1, when either lock is missing or cannot be read, or the change is refused.

Each program below is a version of `apps/my-tasks/src/app.ts`. Build it and serve the page:

```sh
node apps/my-tasks/build.mjs
node apps/my-tasks/server.mjs
```

After the first build, `node apps/my-tasks/build.mjs --app-only` compiles only the app again.

## 3. Open a database

`nc.open` takes the model and its lock. The page fetches the lock, which the server serves as `/model.lock.json`:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const spaces = await db.spaces.list();
console.log(`spaces: ${spaces.length}`);

addEventListener("pagehide", () => {
  db.close().catch(() => {});
});
```

The SDK runs the core in a dedicated worker it starts itself. Your code never sees a key.

The database folds and checks every change by the lock. So build the lock again after every change to `model.ts`. `nc.open` compares the model with the lock: when the model names a collection, field or index the lock does not have, or with another type or options, it fails with `lockOutOfDate`, and its message names what differs and says to run `ncdb model build`.

Every call runs in the browser. A read never waits for the network.

### Where the database lives

The database lives in the origin's private file system (OPFS), under the `name` you give: 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, or `"default"` when you leave it out. Every database of the page's origin shares one pool there, and each name is a file of its own in it. Your app chooses only the name; the browser decides where on the disk OPFS is, and no path of yours reaches it ([RFC 0009, "Open and close"](rfc/0009-sdk-api.md#open-and-close); [RFC 0006, "The browser"](rfc/0006-local-view.md#the-browser)).

The keys are not in OPFS. A page reaches no platform keystore, so the SDK keeps them in IndexedDB, in a database of the same name, sealed under a non-extractable WebCrypto key: the page can use that key, but no code can read its bytes ([RFC 0003, "The member key"](rfc/0003-keys-and-cryptography.md#the-member-key)).

The browser may evict an origin's data when storage runs low, and Safari deletes a site's data after seven days without a visit unless it was added to the home screen. An eviction takes the database and its keys together, and with them every change the relay has not confirmed yet. `nc.open` asks the browser for persistent storage, unless you open with `persistentStorage` set to `"on-request"` and ask later; `db.durability` reports what is at risk, as step 12 shows ([RFC 0006, "Durability of a browser copy"](rfc/0006-local-view.md#durability-of-a-browser-copy)). A private window of Firefox or Safari has no OPFS, and there `nc.open` fails with `storageUnavailable`. The database could live there only in the memory of the tab that owns it (step 8), and would go with that tab when it closed or was hidden, together with every change the relay had not confirmed. So catch the error and tell the user that your app does not work in a private window; [Browser apps and durability](browser-durability.md#private-window) has a text for it:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
try {
  const db = await nc.open({ model, lock, name: "tasks" });
  console.log(`spaces: ${(await db.spaces.list()).length}`);
} catch (error) {
  if (!(error instanceof nc.Error) || error.code !== "storageUnavailable") {
    throw error;
  }
  document.body.textContent =
    "Tasks does not work in a private window. Open it in a normal window.";
}
```

Chromium has OPFS in a private window, so the database opens there; it is deleted when the window closes. Chromium also drops it after about ten minutes with no database of your app open, while the window stays open. The SDK notices on the next open: `nc.open` fails with `storageLost`, so that an empty copy does not replace the user's data in silence. Tell the user, then open with `ifStorageLost: "open-empty"`; the database starts empty under the same member key, and fetches again what the relay holds ([Browser apps and durability](browser-durability.md#storage-lost) has a text for it):

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" }).catch(async (error) => {
  if (!(error instanceof nc.Error) || error.code !== "storageLost") {
    throw error;
  }
  window.alert(
    "This browser deleted what Tasks kept here. Changes not yet sent are lost.",
  );
  return nc.open({ model, lock, name: "tasks", ifStorageLost: "open-empty" });
});
console.log(`spaces: ${(await db.spaces.list()).length}`);
```

### A database for your tests

Your app's tests can open a throwaway database in memory instead of one on OPFS. It takes no `name`, so a test opens as many at once as it needs, each a member of its own, and each writes, reads and syncs with a relay as a database on OPFS does:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  inMemory: true,
  relay: "ws://localhost:7700",
});
console.log(db.durability.current().storage); // "temporary"
await db.close();
```

It needs no OPFS, so it opens in a private window too. It is gone, with its keys and every change the relay has not confirmed, when it closes or its tab goes; `db.durability` reports its storage as `"temporary"`. Never open one for your users' data ([RFC 0009, "Open and close"](rfc/0009-sdk-api.md#open-and-close)).

### Delete a database

An app throws a database away with its keys, such as one a failed import filled before it synced, or a person's database when they sign out or delete their account. Close it first, then delete it by its name:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "import" });
// … the import fails before anything synced
await db.close();
await nc.deleteDatabase({ name: "import" });
```

That deletes its file on OPFS and its key records in IndexedDB ([RFC 0009, "Deleting a database"](rfc/0009-sdk-api.md#deleting-a-database)). A database that never reached a relay, or whose changes a relay has all confirmed, is deleted. One that holds changes no relay confirmed fails with `invalidValue`, and nothing is deleted, unless the app passes `discardUnconfirmed: true` and accepts that those changes are lost. A database open in any tab of the origin, this one included, fails with `invalidValue` too. A name that holds no database resolves. It deletes this device's copy only: the relay and the other members keep theirs. In a Tauri app, pass the same `core: tauri()` as to `nc.open`. `scripts/sdk-browser/deleteDatabase.e2e.test.mjs` runs these cases in a browser.

## 4. Create a space and write

Objects live in a space. A space is what you share: its members read and write it, and nobody else can. A write is one change in one space, signed and encrypted, and resolves when it is saved in the browser.

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const project = await db.spaces.create();
const written = await project.write((tx) => {
  tx.create(model.tasks, { title: "Write the README", status: "open" });
  tx.create(model.tasks, { title: "Buy milk", status: "open" });
});
console.log(`space ${project.id}, tasks ${written.ids.join(", ")}`);

// One create, update or delete is a write of its own.
const [task] = written.ids;
if (task !== undefined) {
  await project.update(model.tasks, task, { status: "done" });
}
```

Both creates in the `write` are one change: other members receive both or neither. The values are typed by the model: `status` takes `"open"` or `"done"`, and a field the model does not name is a type error.

A later page load finds the space in `db.spaces.list()` and opens it with `db.spaces.get(id)`.

### A small file in a field

`nc.file({ inline: true })` declares a field that holds one file of at most 256 KiB, such as a preview, a thumbnail or an icon. The file is in the space's log, so every member holds it and reads it offline. It merges as a basic value, so the last writer wins, and no index can use it ([RFC 0022, "The inline file"](rfc/0022-files-and-images.md#the-inline-file)). This model shows the field on its own, with images that link to tasks; in your app, the collection goes into `model.ts`, and you build the lock again as in step 2:

```ts images.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
  images: nc.collection({
    task: nc.link("tasks"),
    preview: nc.file({ inline: true }),
  }),
});
```

A write takes the file's bytes, and its name and media type, which may be left out. A read gives them back with the file's size:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../images.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "images" });
const project = await db.spaces.create();

const task = await project.create(model.tasks, { title: "Draw the plan" });
const bytes = new Uint8Array(await (await fetch("/plan.webp")).arrayBuffer());
const [taskId] = task.ids;
if (taskId !== undefined) {
  const image = await project.create(model.images, {
    task: taskId,
    preview: { bytes, name: "plan.webp", type: "image/webp" },
  });
  const [id] = image.ids;
  const read = id === undefined ? undefined : await project.get(model.images, id);
  console.log(read?.preview?.type, read?.preview?.size);
}
```

A file above 256 KiB is refused with `fileTooLarge`, and nothing is written. `type` reads `"application/octet-stream"` when the write left it out. Replacing or clearing a file leaves the old bytes in the log, as every overwritten value stays there; a personal one, `nc.file({ inline: true }).personal({ person })`, is sealed under the person key, so erasing the person makes every version of it unreadable. In Rust the value is `nocentraldb::InlineFile`. `nc.file()` without `inline: true` declares a stored file of up to 1 GiB, kept beside the log: a read gives `{ id, name, type, size }`, and its bytes come through `space.files` ([RFC 0009, "Files"](rfc/0009-sdk-api.md#files)). A database in a browser refuses `space.files.add` with `storageUnavailable` until the browser's file store is built; a Tauri app and a database opened with `inMemory: true` hold stored files now. `packages/sdk/test/inlineFile.test.ts` covers the TypeScript SDK, and `crates/nocentraldb/tests/write_inline_files.rs` writes and reads files in the Rust SDK.

## 5. Read an object by its id

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const params = new URLSearchParams(location.search);
const project = await db.spaces.get(params.get("space") ?? "");
const task = await project.get(model.tasks, params.get("task") ?? "");
if (task !== undefined) {
  console.log(`${task.title ?? ""} (deleted: ${task.$deleted})`);
}
```

A field you never wrote reads as `undefined`. A deleted object is still read by its id, with `$deleted` set, so you can show it or restore it with `project.restore(model.tasks, id)`.

## 6. Query through an index

A query reads a declared index: the rows with given values for its leading fields, in index order, a page at a time. There is no other query, so no read can scan a whole collection.

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const open = model.tasks.indexes.byStatus.where("open").take(20);
let page = await db.find(open);
for (;;) {
  for (const task of page.items) {
    console.log(`[ ] ${task.title ?? ""}`);
  }
  if (!page.hasMore || page.cursor === undefined) break;
  page = await db.find(open.after(page.cursor));
}
```

`where` takes one value for each of the index's `where` fields, typed by the fields they fix: here one status. `db.find` reads every space of the database. An index declared with `scope: "space"` reads one space at a time, through `space.find`.

## 7. Follow a query

A subscription gives the query's page at once, and again after every write that touched the collection, whether it came from this tab, another tab or sync. It is how a page keeps a list on screen:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const list = document.querySelector("#open");
const open = model.tasks.indexes.byStatus.where("open").take(50);
const stop = db.subscribe(open, (page) => {
  list?.replaceChildren(
    ...page.items.map((task) => {
      const item = document.createElement("li");
      item.textContent = task.title ?? "";
      return item;
    }),
  );
});

// Call stop() when the list leaves the page.
addEventListener("pagehide", stop);
```

`space.subscribe(model.tasks, id, listener)` follows one object the same way, and `db.changes.subscribe(listener)` names the ids every write touched.

## 8. A second tab

Open the page in a second tab. Both tabs open the database of the same name, and the SDK makes them share it: one tab owns the database and runs its worker, and the other reaches it through that tab. Nothing in your code changes. A write in one tab shows in the other's subscriptions, and when the owning tab closes, another tab takes the database over without losing a write.

When the owning tab is hidden, as when a person switches tabs on a phone, it gives the database up, and the visible tab takes it over, so a phone that freezes the hidden tab does not hold the visible tab's writes. Safari has a limit here, which the end of this step describes. One exception: while a pairing waits for the relay (step 15), the hidden tab keeps the database, for 10 minutes after it was hidden at most, so the person can switch to another app and back without starting again; it still serves the other tabs while it runs. A reload or a closed tab ends the pairing, and the app starts it again.

Every tab must open it with the same lock. A tab that opens it with another lock, such as an old tab after you deployed a new version of the page, fails with `modelRefused`; reloading that tab loads the new version.

So a page opens the database once per tab, by name, as above. One browser holds one database at a time per origin: while a tab has one open, a page of the same origin that opens another name fails. A second member, as in the next steps, is a second browser, or a second profile of the same browser.

### A frozen tab in Safari

In Safari a tab can give the database's storage back only while it still runs. A phone may freeze a hidden tab right after it gave the database up, before it gave the storage back. The visible tab then cannot open the database yet: its writes wait, and run once the frozen tab runs again. They do not fail, but they are not written yet, so they are lost if the user closes the visible tab first. In Chromium and Firefox the visible tab takes over while the hidden tab is frozen.

`db.durability` tells your app while this happens: `waitingForTab` turns true once the tab has waited 1 s for the other tab, and false again when the other tab runs and the waiting writes go through. Tell the user why nothing is saved yet:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const otherTab = document.createElement("p");
otherTab.textContent = "Another tab of this app is open in this browser, and this app can't save here until that tab runs again. Your changes here wait and are saved then.";
document.body.append(otherTab);

db.durability.subscribe((durability) => {
  otherTab.hidden = !durability.waitingForTab;
});
```

[Browser apps and durability](browser-durability.md#another-tab-is-open) has a text for it. A tab that opens the database while the owner is frozen, such as a new tab, waits in `nc.open` itself, and has no `db` yet that could report it; until [NOC-356](https://linear.app/nocentraldb/issue/NOC-356) changes that, your app sees only an `nc.open` that takes long.

### Fill a new database once

Two `nc.open` calls with the same name share one database, in one page as in two tabs, and the second does not wait until the first caller has written anything. So an app that opens the database, sees no spaces and creates its first ones can do it twice: React's StrictMode, an account switch, a quick reload or a second tab each run the check twice, and both runs see the database empty.

Seed under a Web Lock of your app's own, and check again inside it. The lock's name must not start with `nocentraldb/`, which the SDK uses for its own locks. Only the device that created the account seeds: `db.account.origin` is `"created"` there. On a device that was paired or recovered, the account's spaces arrive through sync, so an empty list may only mean "not synced yet". `db.account.spaces()` tells the two apart: once `caughtUp` is true, its list holds every space the account's devices recorded, and an empty list means the account has none.

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

// Resolves once the account space caught up with the relay, with whether the account has no spaces.
function accountHasNoSpaces(): Promise<boolean> {
  return new Promise((resolve) => {
    // The listener runs once the core answered, after `stop` is assigned.
    const stop = db.account.spaces().subscribe(({ spaces, caughtUp }) => {
      if (!caughtUp) return;
      stop();
      resolve(spaces.length === 0);
    });
  });
}

async function seedOnce(): Promise<void> {
  if (db.account.origin === null) return; // waits to be paired
  if (db.account.origin !== "created" && !(await accountHasNoSpaces())) return;
  await navigator.locks.request("tasks-app/seed", async () => {
    // Another open, in this page or another tab, may have seeded while this one waited.
    if ((await db.spaces.list()).length > 0) return;
    const project = await db.spaces.create();
    await project.create(model.tasks, { title: "Write the README", status: "open" });
  });
}

await seedOnce();
```

Do not wait for `caughtUp` on the device that created the account: `caughtUp` stays `false` without a relay and until the first sync with one, so a device that is offline, or has no relay, would never seed.

## 9. Sync through a relay

The relay stores and forwards changes. It holds them encrypted and cannot read them. Each member opens its database with the relay's URL; the SDK syncs in the background, reconnects when the connection drops, and keeps working offline:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const name = new URLSearchParams(location.search).get("name") ?? "tasks";
const db = await nc.open({
  model,
  lock,
  name,
  relay: "ws://localhost:7700",
});

const invitation = await db.invitation();
console.log(`invitation: ${invitation}`);
console.log(`fingerprint: ${invitation.fingerprint ?? ""}`);
```

In a page served over `https://`, the relay's URL is `wss://`; `ws://localhost` is for development.

The invitation is this member's public identity: its public keys and its account's fingerprint, and no secret, so it can travel any way you like. A relay lets only the accounts it knows create spaces. Open the page as `?name=laptop` in one browser and as `?name=phone` in another, or in another profile, and copy both invitations from the console. Then run the local relay from the clone with the invitation of the member that creates spaces, the laptop:

```sh
cargo run -q -p ncdb-relay-server --bin ncdb-relay -- \
  --database relay.sqlite --listen 127.0.0.1:7700 \
  --allow-invitation "ncdb-invite-1:…"
```

Reload both pages once the relay listens; the SDK also connects on its own, after a backoff.

The local relay is for development and small setups. The same relay core also runs serverless on AWS, with DynamoDB and S3: the function is [crates/ncdb-relay-lambda](../crates/ncdb-relay-lambda/README.md) and its infrastructure a CDK app in [infra/aws](../infra/aws/). [The relay](https://nocentraldb.io/docs/concepts/relay/) says what either one sees.

## 10. Add a member to a space

An admin of a space adds a member by its invitation. The first time, the member's account is new to this database: `members.add` fails with `unknownAccount`, which carries the account's fingerprint. A person compares it with the fingerprint the new member shows, the way messaging apps compare safety numbers, and only then does the app pass it. The database remembers it, so a later member of that account needs no comparison.

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "laptop",
  relay: "ws://localhost:7700",
});

// The phone's invitation, as its page printed it.
const text = new URLSearchParams(location.search).get("invitation") ?? "";
const invitation = nc.invitation(text);
const project = await db.spaces.create();

try {
  const added = await project.members.add(invitation, { role: "writer" });
  console.log(added.notice.text);
} catch (error) {
  if (!(error instanceof nc.Error) || error.code !== "unknownAccount") {
    throw error;
  }
  // Show error.fingerprint, and add only after a person confirmed it
  // matches the fingerprint on the new member's screen.
  if (confirm(`Is the fingerprint ${error.fingerprint} on both screens?`)) {
    const added = await project.members.add(invitation, {
      role: "writer",
      fingerprint: error.fingerprint,
    });
    console.log(added.notice.text);
  }
}

// A write resolves in the browser; this waits until the relay holds it.
const written = await project.create(model.tasks, {
  title: "Shared with the phone",
  status: "open",
});
await db.sync.confirmed(written.change);
console.log("The relay holds the task.");
```

`members.add` returns a notice. Its text says what the call does not do: here, that the new member reads the whole history of the space. The new member receives the space at its next sync, and its subscriptions show the space's tasks as they arrive: the phone's page of step 7, opened with `name: "phone"` and the relay, lists "Shared with the phone".

`project.members.list()` lists the members, with the id that `members.setRole(id, role)` and `members.remove(id)` take. Roles are `"reader"`, `"writer"` and `"admin"`.

## 11. Show the sync status

`db.sync` reports the connection, how many of this member's changes the relay has not confirmed, and the last error of syncing. A page follows it to show whether its data has left the browser:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "laptop",
  relay: "ws://localhost:7700",
});

const shown = document.createElement("p");
document.body.append(shown);
db.sync.subscribe((sync) => {
  if (sync.error !== undefined) {
    shown.textContent = `Not syncing: ${sync.error}`;
  } else if (sync.refused > 0) {
    shown.textContent = `The relay refused ${sync.refused} changes`;
  } else if (sync.connection === "connected") {
    shown.textContent =
      sync.unconfirmed === 0
        ? "Saved on the relay"
        : `${sync.unconfirmed} changes not on the relay yet`;
  } else {
    shown.textContent = `Relay: ${sync.connection}`;
  }
});

// The app may stay offline on purpose, and sync again later.
await db.sync.pause();
await db.sync.resume();
```

The relay refuses the changes of a space whose creator's account it does not allow, and `refused` counts them: the database `tasks` of the first steps, opened with the relay above, shows its spaces refused. They stay in the browser, and the relay never shares them.

`connection` is `"connected"`, `"connecting"`, `"offline"` (no relay reachable, and the SDK retries), `"paused"`, or `"none"` without a relay. In a tab that reaches another tab's database, it is the owning tab's connection.

`project.status.current()` and `project.status.subscribe(listener)` report what a space holds that a read does not show, such as changes that wait for a newer version of the app, or the relay's refusal of one of your changes.
## 12. Keep what the browser could lose

`db.durability` answers the question a user of a browser app has: what would I lose if the browser deleted this copy now? It reports whether the browser granted persistent storage, how many of this member's changes the relay has not confirmed, and whether they are at risk. A page that asks for persistent storage only when the user acts opens with `persistentStorage: "on-request"`:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "tasks",
  persistentStorage: "on-request",
});

const warning = document.createElement("p");
const keep = document.createElement("button");
keep.textContent = "Keep my data on this device";
document.body.append(warning, keep);

db.durability.subscribe((durability) => {
  warning.textContent = durability.atRisk
    ? `${durability.unconfirmed} changes exist only in this browser, which may delete them.`
    : "";
  keep.hidden = durability.storage === "persistent";
});
keep.addEventListener("click", () => {
  db.durability.requestPersistent().catch(() => {});
});

// A view rebuild after a model change runs in the background.
const rebuild = db.view.current().rebuild;
if (rebuild !== null) console.log(`rebuilding: ${rebuild.folded} of ${rebuild.total}`);
```

`storage` is `"persistent"` or `"best-effort"` (the browser may delete the copy); `"temporary"`, a database in memory, does not occur in a browser. `atRisk` is true while changes are unconfirmed and storage is not persistent. [Browser apps and durability](browser-durability.md) says what each browser does, and what to tell your users. `db.view` reports a rebuild of the view: `rebuild` is `null` when none runs, else how far it is, as `{ folded, total }` frames of the log.

## 13. Follow your spaces, and leave one

`db.spaces.subscribe(listener)` gives the space list at once, and again when a space is added, left or removed, or this member's role in one changes, as when another member shares a space with it. `space.leave()` removes this member from a space:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const list = document.createElement("ul");
document.body.append(list);
const stop = db.spaces.subscribe((spaces) => {
  list.replaceChildren(
    ...spaces.map((space) => {
      const item = document.createElement("li");
      item.textContent = `${space.id} (${space.role ?? "left"})`;
      return item;
    }),
  );
});
addEventListener("pagehide", stop);

const leave = new URLSearchParams(location.search).get("leave");
if (leave !== null) {
  const project = await db.spaces.get(leave);
  const left = await project.leave();
  console.log(left.notice.text);
}
```

The notice says what leaving does not do: this member keeps its copy of everything it received, and until an admin rotates the space key, the others write under a key it still holds. The last admin of a space cannot leave it; the call fails with `lastAdmin`.

## 14. Read the erasure audit

When a person's personal fields are erased, every member destroys its copy of the person's key and says so. `space.erasures.list()` is the audit: for each erasure, whether it is final, provisional or taken back, who performed and who signed it off, and which members confirmed that they deleted the key:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "tasks" });

const space = new URLSearchParams(location.search).get("space") ?? "";
const project = await db.spaces.get(space);
for (const erasure of await project.erasures.list()) {
  const missing = erasure.members.filter((m) => m.acknowledged === "missing");
  console.log(
    `${erasure.shred}: ${erasure.state}, ${missing.length} members have not confirmed`,
  );
}
```

A member that never comes back online is listed as `"missing"` for good: that is what the audit is for. Every member may read it, a reader too.

## 15. Pair a second device of your own account

A person's devices share one account. The account key stays on the person's devices. A new device opens its database for pairing and shows its invitation, as a QR code or text. It may sync while it waits:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "tablet",
  pairing: "request",
  relay: "ws://localhost:7700",
});
const own = await db.invitation();
console.log(String(own));
// The words a person compares with those the laptop shows, four to a block.
console.log(own.fingerprintWords?.join(" "));

// The answer the laptop shows, once it paired this device.
const answer = new URLSearchParams(location.search).get("answer");
if (answer !== null) {
  const { notices } = await db.account.completePairing(
    nc.pairingAnswer(answer),
  );
  for (const notice of notices) console.log(notice.text);
}
```

A device that holds the account key pairs it, after a person scanned its code or confirmed on both screens that it is their own device. The answer carries the account key, sealed so that only the new device opens it:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "laptop",
  relay: "ws://localhost:7700",
});

// The tablet's invitation, as its page printed it.
const text = new URLSearchParams(location.search).get("invitation") ?? "";
const invitation = nc.invitation(text);
const words = await db.account.pairingFingerprintWords(invitation);
if (confirm(`Does the tablet show these words?\n${words.join(" ")}`)) {
  const paired = await db.account.pair({ kind: "device", invitation });
  console.log(String(paired.answer));
  console.log(`added to ${paired.added.length} spaces`);
}
```

Before it pairs, the person checks that the invitation is the tablet's: both screens show the same fingerprint, as 32 words of the PGP word list in eight blocks of four ([RFC 0019, "R2. The fingerprint as words"](rfc/0019-pairing-through-the-relay.md#r2-the-fingerprint-as-words)). The words show the whole digest, so they are not a shorter code to type; `db.account.pairingFingerprint` gives the same fingerprint as twelve blocks of five digits. `packages/sdk/test/fingerprintWords.test.ts` covers both sides.

The laptop adds the new device to every space where it is an admin, each with its notice in `paired.added`. `paired.askAdmins` lists the spaces whose admins your app asks to add it.

### Show the invitation as a QR code

A scanned code is the shortcut where the device that pairs has a camera: it proves the two devices are side by side. The invitation is plain text, so any QR library carries it. The SDK depends on none; the examples use [`qrcode`](https://www.npmjs.com/package/qrcode) to draw the code and [`jsqr`](https://www.npmjs.com/package/jsqr) to read it, which your app adds itself.

The new device draws its invitation where step 15 printed it:

```ts
import { nc } from "@nocentraldb/sdk";
import QRCode from "qrcode";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "tablet",
  pairing: "request",
  relay: "ws://localhost:7700",
});
const canvas = document.querySelector("canvas");
if (canvas !== null) {
  await QRCode.toCanvas(canvas, String(await db.invitation()), {
    errorCorrectionLevel: "M",
  });
}
```

The device that pairs reads it from its camera, and hands the text to `nc.invitation`:

```ts
import { type Invitation, nc } from "@nocentraldb/sdk";
import jsQR from "jsqr";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "laptop",
  relay: "ws://localhost:7700",
});
const video = document.createElement("video");
video.srcObject = await navigator.mediaDevices.getUserMedia({
  video: { facingMode: "environment" },
});
await video.play();

/** The text of the first QR code the camera sees. */
const scan = (): Promise<string> =>
  new Promise((found) => {
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("2d", { willReadFrequently: true });
    const look = () => {
      canvas.width = video.videoWidth;
      canvas.height = video.videoHeight;
      context?.drawImage(video, 0, 0);
      const frame = context?.getImageData(0, 0, canvas.width, canvas.height);
      const code = frame && jsQR(frame.data, frame.width, frame.height);
      if (code) found(code.data);
      else requestAnimationFrame(look);
    };
    look();
  });

/** The first invitation the camera sees; any other QR code is skipped. */
const scanInvitation = async (): Promise<Invitation> => {
  for (;;) {
    try {
      return nc.invitation(await scan());
    } catch (error) {
      if (!(error instanceof nc.Error) || error.code !== "invalidValue") {
        throw error;
      }
    }
  }
};

const invitation = await scanInvitation();
if (confirm("Pair this device with your account?")) {
  const paired = await db.account.pair({ kind: "device", invitation });
  console.log(String(paired.answer));
}
```

`nc.invitation` checks only the text's form and fails with `invalidValue` for any other code the camera sees; `pair` checks the rest. The table gives the QR code each invitation needs in byte mode, which carries the text as it is; a test of the Rust SDK pins the sizes:

| Invitation | Bytes | Characters as text | Level L | Level M | Level Q | Level H |
| --- | --- | --- | --- | --- | --- | --- |
| Waiting to be paired (version 2), which pairing reads | 66 | 102 | version 5 | version 6, 41 × 41 modules | version 8 | version 10 |
| Of a member with an account (version 1 with its statement), which `members.add` reads | 267 | 370 | version 13 | version 15, 77 × 77 modules | version 18 | version 20 |

Level M, which survives about 15 % of the code being unreadable, suits a code on a screen. A camera reads a module of about half a millimetre, so the pairing code, with its quiet zone of four modules on each side, reads at about 2.5 cm across and the larger one at about 4.5 cm: both fit a phone's screen at its normal size. The half millimetre is a rule of thumb, not a test with a camera. The sizes are those of the layouts in [RFC 0003, "Invitation"](rfc/0003-keys-and-cryptography.md#invitation).

## 16. Remove a lost device

The first open of an account creates its recovery code: twelve words, which `db.account.recoveryCode()` gives your app until the person proves they stored them by typing two of them back. `challenge()` names the two positions, which the SDK picked at random, and `confirm()` takes the words typed there:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "laptop" });

const code = await db.account.recoveryCode(); // null once confirmed
if (code) {
  alert(`Write these words down: ${code.words().join(" ")}`);
  const [first, second] = code.challenge();
  await code.confirm([
    prompt(`Word ${first} of your recovery code`) ?? "",
    prompt(`Word ${second} of your recovery code`) ?? "",
  ]);
}
```

Letter case and spacing do not matter. A word that does not match fails with `invalidValue`, which names its position but never a word, and the SDK keeps the code, so the person can look again and retry.

When a device is lost, another device of the account removes it with those words. That removes it from every space this device administers and gives the account a new account key, so the lost device's is no longer accepted:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "laptop",
  relay: "ws://localhost:7700",
});

// The lost device's member id, from space.members.list().
const lost = new URLSearchParams(location.search).get("member") ?? "";
const words = prompt("Your recovery code") ?? "";
const { removed, askAdmins, notice } = await db.account.removeMember(lost, {
  recover: words,
});
console.log(`removed from ${removed.length} spaces`);
console.log(`ask the admins of ${askAdmins.length} more spaces`);
console.log(notice.text);
```

Each space in `removed` comes with the notice `memberRemoved`. `askAdmins` lists the spaces where no device of the account is an admin, whose admins your app asks to remove it. The notice `accountKeyRenewed` says that members that have not learnt the new account key yet still accept the old one. The words are never logged; a code that is not this account's fails with `notAllowed`, and nothing is removed.

The recovery code restores the account, not its spaces. The relay holds only ciphertext, so a space comes back only when another of its members adds the new device. A space whose only member was the lost device is lost for good. A space's status says when this device is that only member, so your app can warn the person:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "laptop" });
const project = await db.spaces.create();

project.status.subscribe((status) => {
  if (status.onlyMember) {
    console.warn("Only this device holds this space. Losing it loses the space.");
  }
});
```

`onlyMember` turns false once a second member joins the space and true again when it leaves or is removed. To keep a space safe, add a second member (step 10): another person, or an agent that runs elsewhere. A second device of your own account counts too: pairing adds it to every space this device administers (step 15).

## 17. Tell whether a derived result is still current

An app or an agent that derives a result from objects, such as a summary of a few tasks, can tell later whether the result still covers every change of its inputs. It takes the causal version of the inputs, stores it with the result, and later compares it with the version the inputs have then ([RFC 0009, "The causal version of objects"](rfc/0009-sdk-api.md#the-causal-version-of-objects)). The version is text. This model shows a collection that keeps it on its own; in your app, the collection goes into `model.ts`, and you build the lock again as in step 2:

```ts summaries.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
  summaries: nc.collection({ text: nc.string(), covers: nc.string() }),
});
```

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../summaries.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "summaries" });
const project = await db.spaces.create();
const tasks = await project.write((tx) => {
  tx.create(model.tasks, { title: "Write the README" });
  tx.create(model.tasks, { title: "Buy milk" });
});

const covers = await project.version(tasks.ids);
const summary = await project.create(model.summaries, {
  text: "Two tasks: the README and the milk.",
  covers,
});

// Later, on this member or another one.
const [id] = summary.ids;
const stored = id === undefined ? undefined : await project.get(model.summaries, id);
if (stored?.covers) {
  const order = await project.compare(stored.covers, await project.version(tasks.ids));
  if (order === "before") console.log("the tasks changed since the summary");
  if (order === "unknown") console.log("compare again after the next sync");
}
```

`compare` answers `"before"` when the inputs have changes the stored version misses, `"after"` the other way round, `"equal"` when both name the same changes, and `"concurrent"` when each misses changes of the other. It answers `"unknown"`, never a wrong order, when this copy does not yet hold, or cannot read yet, a change one of the versions names; compare again after a sync. A version covers the objects named, not the objects they link, and only the changes this copy has folded. A change this copy holds but cannot read yet, because a newer SDK wrote it or it waits for its key, counts as not received, so two copies can give different versions of the same changes for a while: compare versions with `compare`, not by their text. A version of another space is refused with `invalidValue`. Each call walks the space's log. In Rust, `Space::version` gives a `Version` and `Space::compare` an `Order`. `packages/sdk/test/causal.test.ts` covers the calls.

## What the browser SDK does not do yet

RFC 0009 names more than the browser SDK has today. This guide leaves out what it lacks:

- **Node.js.** `nc.open` runs in a browser. The options `path`, `keyFile` and `agent` of RFC 0009 are not there yet.
- **`space.inspect`,** the details of a conflict.

## Where to go next

- [apps/tasks-ts](../apps/tasks-ts/README.md) is a finished page with the model above, with a test that drives it in Chromium.
- [RFC 0009](rfc/0009-sdk-api.md) describes every call, error and report.
- [Browser apps and durability](browser-durability.md) says what a browser copy keeps, what is lost when, and what to tell users.
- [The FAQ](faq.md) answers what the relay sees, how conflicts merge and how the schema changes.
