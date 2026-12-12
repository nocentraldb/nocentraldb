# RFC 0009: The SDK API for apps

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-64

This RFC defines the API an app or an agent uses to work with NoCentralDB: how it opens a database, writes and reads objects, follows them live, creates spaces and adds members, and learns how far its copy is synced and how durable it is. It defines the API in TypeScript (`@nocentraldb/sdk`) and in Rust (`nocentraldb`), the two SDKs [GENESIS.md](../../factory/GENESIS.md) names.

The decided RFCs define what lies under these calls, and this RFC names the calls in between. [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) says which RFC defines what. Every name below links the RFC it builds on, and where an RFC is silent, this RFC says so. GENESIS.md counts public API names among what a user sees first, and RFC 0004, RFC 0005 and RFC 0008 left the names of reads and roles to the SDK, so this RFC is where they are decided.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built, in both SDKs: opening, writing, reading, queries and subscriptions, spaces, members and their notices, the erasure audit, the space and sync status, the view report, accounts, synced ad-hoc spaces, erasing a person, and moving an object, `space.move` and `space.moves`, except an object that holds a personal value, which the move refuses with `notAllowed` until personal fields in a move are built. Not built: the TypeScript SDK in Node.js, with its options `path`, `keyFile`, `inMemory`, `agent` and `subAgent`; the option `warnings`; `space.inspect`, `space.outcome`, `$conflicts` and `$raw`; `$erased` and `samePersonAs` in TypeScript; the error `deprecated`; `db.durability` in Rust; local or personal ad-hoc copies; personal fields in a move; the causal version of objects, `space.version` and `space.compare`; and who wrote a change and an object's history, `space.author` and `space.history`. Inline files, `nc.file({ inline: true })`, came after 0.1. Stored files, `nc.file()` and `space.files`, are not built ([Files](#files)).

**How to give feedback.** Reply in this RFC's discussion, [RFC 0009: The SDK API for apps](https://github.com/nocentraldb/nocentraldb/discussions/149), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

## What this RFC does not cover

- **Computed fields and views.** RFC 0005 reserves `computed`, `views`, `nc.reach` and `nc.view`; a later RFC designs them. This RFC lets a view be queried like an index, with `take` and `after`, as RFC 0001 shows, and designs nothing else about it.
- **Streams.** `nc.stream` is reserved (RFC 0005). Its write and read calls, such as appending a chunk, belong to its RFC. Rich text's calls, such as `space.richText` and an anchored edit, belong to [RFC 0013](0013-rich-text.md).
- **Work orders and erasure.** How an erasure is started, claimed and signed off is the work-order RFC's. RFC 0003's sketch `db.workOrders.erase` stays a sketch. Until that RFC, both SDKs erase a person with `Db::erase`, in TypeScript `db.erase`, and a sign-off the app carries as text: these are interim calls that the work-order RFC will replace ([The Rust SDK](#the-rust-sdk); [Personal fields](#personal-fields); 2026-11-15, NOC-326; 2026-11-20, NOC-362).
- **Accounts.** How a second device or an agent joins a person's account, and recovery, are [RFC 0010](0010-accounts.md)'s. This RFC lists the calls it names ([Accounts and devices](#accounts-and-devices)).
- **Members that reach each other directly in island mode.** How two members find each other is a later RFC ([RFC 0007, "Island mode"](0007-relay.md#island-mode)), so the SDK has no API for it yet.
- **Bindings for UI frameworks**, such as a React hook. They can wrap `subscribe` later.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Database, `db` | What `nc.open` returns: one member's copy of all its spaces on one device ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives)). |
| Space handle | What `db.spaces.get` and `db.spaces.create` return: the calls of one space. The examples name it `project`. |
| Transaction | The writes an app collects in one `space.write` call. It becomes exactly one change ([RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit)). |
| Query | A declared index, the values of its equality prefix, a page size and an optional cursor ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)). |
| Page | At most N objects of a query in index order, and the cursor after the last one ([RFC 0006, "Ordered pages"](0006-local-view.md#ordered-pages)). |
| Report | A value the SDK keeps current and an app can read or follow, with `current()` and `subscribe(listener)`, in the shape [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports) gives `db.durability`. |

## The API in one page

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "./model";
import lock from "./model.lock.json";

const db = await nc.open({ model, lock, relay: "wss://relay.example.com" });
const project = await db.spaces.create();

const { ids } = await project.write((tx) => {
  const task = tx.create(model.tasks, { title: "Write RFC 0009", status: "open", priority: 1 });
  tx.update(model.tasks, task, { tags: nc.add("docs") });
});

const page = await db.find(model.tasks.indexes.byStatusPriority.where("open").take(50));
const stop = db.subscribe(model.tasks.indexes.byStatusPriority.where("open").take(50), (fresh) => render(fresh));

await project.members.add(invitation, { role: "writer" });
db.sync.current(); // { connection: "connected", unconfirmed: 0, ... }
```

- **One database per member.** `nc.open` opens this member's copy of all its spaces from the app's `model.lock.json`, and checks the lock on the device, as RFC 0005 requires.
- **Objects live in a space.** Reads and writes of single objects go through a space handle. Queries go through `db`, because an index spans every space of the member, unless the index is declared per space. An object id is unique only in its space, every write is one change in one space, and every right is per space, so the space is the natural receiver; queries span spaces because RFC 0006 keeps one database per member for exactly that. Everything on `db`, with an object reference `{ space, id }`, was not taken.
- **One write, one change.** `space.write` collects creates, updates and deletes and turns them into one signed, encrypted change; a write above the relay's change limit of 16 MiB becomes several, split between objects. It resolves when the change is in the local log and folded into the view; the relay comes later.
- **Plain values, details on demand.** A read returns a plain object, typed by `nc.Infer`. Conflicts, lost removals and link statuses are flagged on it and read in full with `space.inspect`.
- **Reports, not exceptions, for what syncing finds.** Parked, rejected and refused changes, gaps, exposure and the relay connection are reports an app reads or follows. Errors are thrown only for what the app asked and the SDK refuses.
- **The same API in Rust**, in snake case, as [The Rust SDK](#the-rust-sdk) shows.

## Open and close

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "./model";
import lock from "./model.lock.json";

const db = await nc.open({
  model,                              // the TypeScript model: types and handles
  lock,                               // model.lock.json: the rules the core folds by
  relay: "wss://relay.example.com",   // optional; without it, the database stays local
  name: "default",                    // in a browser, which database; "default" if left out
  persistentStorage: "on-open",       // RFC 0006; or "on-request"
  ifStorageLost: "refuse",            // RFC 0006; or "open-empty"
  warnings: true,                     // RFC 0006
  files: "all",                       // RFC 0022; keeps every stored file local, for a full copy
  fileCacheLimit: 104_857_600,        // RFC 0022; the largest stored file this device keeps, in bytes
  discardWhenRemoved: false,          // true: discard a space's copy once this member is out of it
});

await db.close();
```

**What `nc.open` does,** in this order:

1. **Opens the member's database** on this device, and creates the member key on first open ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)). In a browser it starts the worker, and if another tab owns the database, it reaches that tab instead ([RFC 0006, "The browser"](0006-local-view.md#the-browser)).
2. **Checks the model against the lock.** The core folds only by the lock ([RFC 0005](0005-schema-and-model-lock.md), "The core and both SDKs read only the lock"). The TypeScript model gives the app its types and its handles, such as `model.tasks`. `nc.open` checks that every collection, field and index the model names is in the lock with the same type and options, and fails with `lockOutOfDate` otherwise, because a developer who changed the schema and did not run `ncdb model build` would write fields no lock knows. The lock gives the rules and the model the types and handles, which keeps both what RFC 0005 says (the core reads only the lock) and what RFC 0006 names (`nc.open({ model, ... })`). Two other forms were not taken: `nc.open({ lock })`, typed with a generic, with handles from the lock by name, which loses the handles that make queries typed; and a module that `ncdb model build` also writes and that exports both, which adds a generated file to every app's repository. An SDK that reads the TypeScript model alone and builds the lock in memory was not taken either: the lock is the contract every runtime reads, and building it on the device would skip the build's history and its check ([RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device)).
3. **Checks the lock on the device.** It runs the additive check between the newest lock the database has been opened with and this one, and refuses with `modelRefused`, naming each refused change, if the `model.id` differs, or the lock is neither an additive successor of the newest lock nor an older lock the newest one descends from. A newer lock takes the newest lock's place; an older one opens the database as an old client and leaves the newest lock as it is. It deletes and rewrites nothing ([RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device)).
4. **Brings the view up to date.** It adds columns, tables and indexes for an additive change, folds parked operations that are now known, and starts a full rebuild where RFC 0006 asks for one ([RFC 0006, "Rebuilding the view"](0006-local-view.md#rebuilding-the-view)). `nc.open` resolves before a rebuild ends; the app reads the old view meanwhile, and `db.view` reports the rebuild's progress.
5. **Starts syncing** in the background when a relay is given ([Sync and status](#sync-and-status)), and asks the browser for persistent storage unless the app opened with `persistentStorage: "on-request"` ([RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)).

**Where the database lives.** In Node.js, the TypeScript SDK runs the core as a native addon, built with napi-rs, that wraps the Rust SDK: SQLite on disk, the platform keystore and native speed, the same code as the Rust SDK. On a platform without a prebuilt binary, it falls back to the wasm core, as the browser runs it. So `nc.open` takes the options of the Rust SDK under the names `path`, `keyFile`, `inMemory` and `agent`, with the same meaning: `path` names a directory the SDK owns, `keyFile` keeps the keys in that file for a headless agent with no keystore, `inMemory` keeps the database and its keys in memory for tests, and `agent` certifies the member as an agent ([The Rust SDK](#the-rust-sdk)). Both SDKs name the same options the same way.

- **Opened with neither `path` nor `inMemory`,** it is refused with `invalidValue`: the app must say where its data lives, so no data lands where the app did not say. In memory by default would be safe for tests, but an app that forgets its path loses its data silently; the platform's app data directory by default would be convenient, but is not where the SDK keeps a database ([The Rust SDK](#the-rust-sdk)).
- **With no platform keystore reachable and no `keyFile`,** it fails with `keyStoreUnavailable`, whose message names the `keyFile` option. A headless machine often has no keystore, and the code tells the developer what to do, while a key reaches disk only in a file the app chose. A key file in the database's directory, made without being asked, was not taken, because a key on disk that nobody chose is the risk RFC 0003 avoids ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)); nor was `storageFailed`, which needs no new code but does not tell the developer what to do.
- **Node.js only, except `inMemory`.** The browser has no path, takes `inMemory` for tests (below), and keeps the key of a database on OPFS as [RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext) says.

**In a browser,** `name` names the database: 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, `"default"` when the app leaves it out, and any other name fails with `invalidValue` ([RFC 0006, "The browser"](0006-local-view.md#the-browser)). The SDK runs the core in a dedicated worker it starts itself. `@nocentraldb/sdk` ships the worker script and the core's WebAssembly module in its build output, and finds them with `new URL(..., import.meta.url)`, which bundlers such as Vite resolve, so the app passes no URL (2026-11-12, NOC-274). An option that names the worker's URL was not taken: every app would have to copy files the package already carries.

**Spaces of another model.** A space records the `model.id` it was created with in its genesis ([RFC 0008, "What it names"](0008-membership.md#what-it-names)). `nc.open` does not fail because one space belongs to another model. That space's changes are not folded, nothing is written into it, and `db.spaces.get` on it throws `spaceOfAnotherModel`, an error that names both model ids, as NOC-57 builds it. `db.spaces.list()` shows the space with that state, so an app can tell its user which spaces it cannot open.

**A throwaway database for an app's tests.** In a browser, `nc.open({ model, lock, inMemory: true })` opens a database that lives in the worker's memory, with its keys, as `inMemory` does in Node.js, so a test reads the same in both. It takes no OPFS, no name and no lock between tabs, and leaves nothing in IndexedDB or on OPFS. It is gone, with its keys, when it closes or its tab goes. `db.durability` reports its storage as `"temporary"`. Each such database is a member of its own, with a member key drawn at open, so a test opens as many at once as it needs, and each writes, reads, queries and syncs with a relay as a database on OPFS does. `inMemory` together with `name` fails with `invalidValue`, since the two name different places. A database in memory loses every change no relay confirmed when it goes, so an app opens one for its tests, never for its users' data. An app that asked for memory is told what it gets, so the refusal of a private window below does not apply to it. Keeping the member key in the worker's memory only departs from [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key), which keeps a browser database's key record in IndexedDB.

**Persistent storage the browser has not granted** is not an error: a browser copy opens as `best-effort`, and `db.durability` reports it ([RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)). **No OPFS at all**, as in a private window of Firefox or Safari, is: `nc.open` without `inMemory` fails with `storageUnavailable`, since the copy could live only in one tab's memory (2026-11-16, NOC-347). A full disk or quota fails a write with `storageFull`, never silently ([RFC 0006, "The browser"](0006-local-view.md#the-browser)). **A database whose files the browser dropped** while IndexedDB kept the SDK's record of it, as Chromium does with a private window's OPFS after about ten minutes with no database open, is refused with `storageLost`, until the app opens with `ifStorageLost: "open-empty"`, which starts it empty under the same member key (NOC-445; [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)).

**The relay URL in a browser** is `wss://`, except for `ws://localhost` while developing: a page served over `https://` cannot open a `ws://` connection, and the browser refuses it. The SDK adds no rule of its own; a `ws://` URL the browser refuses leaves the database offline.

**`db.close()`** ends the relay connection, the subscriptions and, in a browser, the tab's ownership of the database, so another tab can take it over. Every write that resolved is already committed, so closing loses nothing; unconfirmed changes stay in the log and are pushed on the next open ([RFC 0007, "Island mode"](0007-relay.md#island-mode)). Every call on a closed database fails with `closed`.

### Deleting a database

```ts
await nc.deleteDatabase({ name: "import" });                             // in a browser
await nc.deleteDatabase({ name: "import", core: tauri() });              // in a Tauri app
await nc.deleteDatabase({ name: "notes", discardUnconfirmed: true });    // loses unconfirmed changes
```

```rust
nocentraldb::delete_database("./data").await?;
nocentraldb::delete_database_with("./data", DeleteDatabase {
    discard_unconfirmed: true,
    ..DeleteDatabase::default()
}).await?;
```

**`nc.deleteDatabase`** deletes a closed database together with its key on this device. In a browser, that is its file on OPFS and its key records in IndexedDB. Natively, in a Tauri app or through the Rust SDK, it is its files and its entry in the platform keystore, or the key file the app names. An app throws a failed import away with it before anything syncs, and removes the database when a person signs out or deletes their account.

- **What it may delete.** A database that never reached a relay is deleted with everything it holds. A database whose changes a relay has all confirmed is deleted too. A database that reached a relay and holds changes no relay confirmed fails with `invalidValue`, and nothing is deleted. A change the relay refused counts as unconfirmed. The app deletes such a database anyway with `discardUnconfirmed: true`, `discard_unconfirmed` in Rust, and the unconfirmed changes are lost.
- **Only a closed database.** A database that is open in this process, in a window of the Tauri app or in a tab of the browser, this tab included, fails with `invalidValue`, and nothing is deleted.
- **A database that does not exist** resolves, and what is left of it is deleted, such as a keystore entry whose files are gone.
- **Which database.** `name` follows `nc.open`'s rule for a browser database's name, and another name fails with `invalidValue`. `core` names the native core the database lives in, as `nc.open` takes it. In Rust, `path` is the directory `OpenOptions::path` named. The SDK deletes the database's files there. `DeleteDatabase { discard_unconfirmed, key_file }` holds the options, and `key_file` names a key file the SDK deletes too. With no platform keystore reachable and no `key_file`, the call fails with `keyStoreUnavailable`, and nothing is deleted.
- **What it does not do.** A native database holds no lock across processes, so the SDK does not see a database another process has open; that process loses what it writes after the delete. The call deletes this device's copy only: the relay and the other members keep theirs. This call deletes a whole database, not one space of it.

## Write

### One write, one change

```ts
const result = await project.write((tx) => {
  const task = tx.create(model.tasks, { title: "Ship the SDK", status: "open", priority: 2 });
  tx.update(model.tasks, otherTaskId, { dependsOn: nc.add(task) });
  tx.delete(model.tasks, staleTaskId);
});

result.change; // the change id
result.ids;    // the ids of the objects this write created, in order
```

`space.write` takes a function that records writes on `tx`. When the function returns, the SDK turns the records into **one change** of that space: the core signs and encrypts it, appends it to the log and folds it in one transaction, and `write` resolves ([RFC 0006, "The member's own writes"](0006-local-view.md#the-members-own-writes)). The app reads its write from the view at once, with or without a relay. A write is never sent before it is folded.

The calls on `tx`, and the operations they become ([RFC 0004, "Operation numbers"](0004-merge-rules-basic-types.md#operation-numbers)):

| Call | Operations in the change |
| --- | --- |
| `tx.create(collection, values)` | Create (0), then one operation per field in `values`. Returns the new object's id, 128 random bits drawn on the device ([RFC 0002, "Object ids"](0002-change-and-log-format.md#object-ids)). In an edge collection the id derives from the ends instead ([RFC 0018, "Unique per pair"](0018-model-api-for-placement.md#unique-per-pair)): the create of an edge the copy holds writes no create (0), only the fields that differ from what the copy reads, after delete (4) with `false` when the copy holds it deleted, and its id is among the write's `ids`; a create without an end is `invalidValue`, naming the end. In TypeScript the core derives the id, so `tx.create` on an edge collection returns `void`, and the id comes back in the write's `ids` (2026-11-28, NOC-620); Rust's `tx.create` returns it. |
| `tx.update(collection, id, values)` | One operation per field in `values`. An end of an edge is `notAllowed`, naming the end: an edge to another target is another edge. |
| `tx.delete(collection, id)` | Delete (4) with `true`. |
| `tx.restore(collection, id)` | Delete (4) with `false` ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)). |

`project.create(collection, values)`, `project.update(collection, id, values)`, `project.delete(collection, id)` and `project.restore(collection, id)` are shorthands for a `write` with one call; each is one change.

One call maps to one change, so the app sees exactly what is atomic, up to the relay's change limit.

**A write above the change limit is split** (2026-11-23, NOC-431). The relay accepts no change above 16 MiB ([RFC 0007, "Large changes"](0007-relay.md#large-changes)). When the change of a write would exceed it, the SDK splits the write into several changes, each within the limit, and only between objects: every operation of one object stays in one change. Each part depends on the part before it, and the member folds every part in one transaction, so on the writing device the write stays atomic, and `write` resolves once all parts are folded. `result.change` is then the last part's id, which depends on every other part. **On other devices a split write is not atomic.** The parts arrive and fold one by one, so another member can see part of the write before the rest arrives, and a part the relay refuses, for example because the author lost write access between two parts, leaves the others standing. Convergence holds: every member folds the same changes to the same state. A write of a few hundred objects, as [the bulk-import guide](../bulk-import.md) recommends, stays far below the limit and is always one change. One operation, or the operations of one object together, that do not fit into one change are refused with `tooLarge`, before anything is written; the error names the object, the size and the limit. Large values belong in types that split them into chunks, which later RFCs bring. Not taken: refusing every write above the limit, which would make a bulk import fail on a size the app cannot see; keeping such a change on the writing device, where it never reached another member.

The forms not taken:

| Rejected | Why |
| --- | --- |
| An async callback that may read inside the transaction | It suggests an isolation that does not exist, because a fold may run between the reads. |
| Only single calls, each one change | "Create a task and link it" would be two changes that another member may receive apart. |
| An ORM in which an object is a class instance that saves itself | Hides when a change is written and how many changes a save makes; one write must be one visible change, with its own checks. |
| A write that resolves only when the relay accepts it | Puts the network on the write path, so island mode would stall every write; RFC 0006 folds the member's own write first. A promise per write is offered instead (`db.sync.confirmed`). |
| A compare-and-set write ("only if the value is still X") | No member can know what an offline member wrote; it would fail or succeed differently per member ([RFC 0001, "What it is not"](0001-nocentraldb.md#what-it-is-not)). |
| Transactions across spaces | A change never spans two spaces ([RFC 0002, "Operations: object, field and value"](0002-change-and-log-format.md#operations-object-field-and-value)). |
| One space handle per object type, such as `db.tasks.create` | Mixes the model into the database's namespace, where a collection named `spaces` or `sync` would collide. |

**What a transaction is, and is not.**

- **Atomic in its checks, in one space.** The signature, the membership check and the decryption cover the change as a whole, so every member accepts all of it or none ([RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit)). A change never spans two spaces, so neither does a write. An app that writes into two spaces makes two writes, and each may be accepted or rejected on its own.
- **Not isolated.** The function records; it does not read. It gets no view of the transaction's own writes, and it must not await anything: the SDK collects the records when the function returns. Read first, then write.
- **No guard against concurrent writes.** Another member may write the same field at the same time, offline. The fields merge by their types, and a write that loses stays identifiable ([RFC 0002, "A late change stays identifiable"](0002-change-and-log-format.md#a-late-change-stays-identifiable)). There is no "write only if unchanged", because no member can know what an offline member does (RFC 0001, [What it is not](0001-nocentraldb.md#what-it-is-not)).
- **An old client may show part of it.** A `write` that sets a field an old client does not know shows on that client without that field, until it upgrades ([RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit)).
- **The net effect per field.** A `write` that sets one field twice writes its last value; an element added and then removed in one `write` is written as RFC 0004 says ([RFC 0004, "The arguments of each operation"](0004-merge-rules-basic-types.md#the-arguments-of-each-operation)). An operation cannot name another operation of its own change, so the SDK encodes the net effect.

### Field operations per field type

`values` maps field names to what to write. The field's type decides what a value means ([RFC 0005, "Field types"](0005-schema-and-model-lock.md#field-types); [RFC 0004](0004-merge-rules-basic-types.md)):

| Field | Write | Operation |
| --- | --- | --- |
| `nc.string`, `nc.int`, `nc.float`, `nc.boolean`, `nc.oneOf` | The value, such as `{ priority: 3 }`. `null` clears the field. | set (1). `replaces` names the winner and every conflict the copy holds ([RFC 0004, "Basic values"](0004-merge-rules-basic-types.md#basic-values)). |
| `nc.date`, `nc.timestamp` | A day as its `"YYYY-MM-DD"` string, such as `{ doneOn: "2026-11-21" }`, and a point in time as a `Date`, such as `{ occurredAt: new Date() }`. `null` clears the field. In Rust a `Date` or a `Timestamp`. | set (1), as a basic value ([RFC 0004, "Days and points in time"](0004-merge-rules-basic-types.md#days-and-points-in-time)). |
| `nc.link` | The target's object id, or `null`. In Rust an `ObjectId`, or a `Reference` into the object's own space; one into another space is `InvalidValue`, naming the field. | set (1), as a basic value. |
| `nc.ref` | `{ space, id }`, the target's space id and object id, as a read gives it; an object the SDK read, of which it takes `$space` and `$id`; or a bare object id, which names the written object's own space ([RFC 0018, "One function, two cases"](0018-model-api-for-placement.md#one-function-two-cases)). `null` clears it. In Rust a `Reference`, `Reference::from(&object)` of an object the SDK read, or an `ObjectId`. A field written `nc.ref` that the lock keeps as `ncdb/link` takes the same forms, and a target in another space is `invalidValue`, naming the field ([RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)). | set (1), as a basic value ([RFC 0004, "References"](0004-merge-rules-basic-types.md#references)). |
| `nc.file({ inline: true })` | `{ bytes, name, type }`: the file's bytes, a `Uint8Array` of at most 256 KiB; its name, which may be left out; and its media type, `"application/octet-stream"` when left out. `null` clears the field. In Rust an `InlineFile`. | set (1), as a basic value whose value is the inline file: its bytes in blocks of 65,536 bytes, its size, its media type and its name ([RFC 0004, "Inline files"](0004-merge-rules-basic-types.md#inline-files); [RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file)). |
| `nc.file()` | The file `space.files.add` returned ([Files](#files)). `null` clears the field. In Rust a `File`. | set (1), as a basic value whose value is the stored file's reference: its file id, its file key, its size, its media type and its name ([RFC 0004, "Stored files"](0004-merge-rules-basic-types.md#stored-files); [RFC 0022, "How a field refers to a stored file"](0022-files-and-images.md#how-a-field-refers-to-a-stored-file)). |
| `nc.set`, `nc.links` | `nc.add(...elements)` or `nc.remove(...elements)`. | add (2) per element, or remove (3) per element with `observed`, the tags of its additions the copy holds ([RFC 0004, "Sets"](0004-merge-rules-basic-types.md#sets)). |
| A plugin's type | A `Data` value, which the plugin's write function turns into operations ([RFC 0011, "The field type a plugin implements"](0011-plugin-field-types.md#the-field-type-a-plugin-implements)). | The plugin's operations, 64 and up. |

- **Every write resolves the conflicts the copy holds.** A set replaces the winner and every conflict on this device, as RFC 0004 defines it. An app that shows conflicts to a person before writing gets what RFC 0004 intends: the person decides with the conflict in front of them. An app that writes without looking resolves them too; [Read and query](#read-and-query) says how to find them first.
- **A deliberate re-add.** `nc.add(e)` names the lost removals of `e` the copy holds in `replaces`, so they stop counting as lost ([RFC 0004, "Sets"](0004-merge-rules-basic-types.md#sets)).
- **A set is never written whole.** There is no "set the tags to exactly these", and no whole array that the SDK turns into additions and removals: it would remove what a concurrent member added without its author having seen it, so the intent "exactly these" cannot converge under RFC 0004's add wins.
- **A reference takes what a read gives, and the shorter forms.** `{ space, id }` is how a reference reads. An object the SDK read is shorter for an app that holds the target, and the SDK takes only its `$space` and `$id`, so the write depends on nothing else of the read. A bare object id names the written object's own space, as a link's value does, so an app writes a reference into its own space as it writes a link ([RFC 0018, "One function, two cases"](0018-model-api-for-placement.md#one-function-two-cases)). The value stored is `[space id, object id]` in every case. In Rust, `Reference::from(&object)` takes a read `Object`'s `space()` and `id()` (2026-11-27, NOC-573).
- **`undefined` writes nothing.** A key with the value `undefined` is ignored, so an app can pass a partial object. Every field may be unset ([RFC 0005, "No required fields and no defaults"](0005-schema-and-model-lock.md#no-required-fields-and-no-defaults)).
- **Strings are NFC-normalised** before they are written ([RFC 0005, "Field types"](0005-schema-and-model-lock.md#field-types)).

**What the SDK refuses,** before anything is written, with an error and no change:

- a value that does not fit the field's kind, such as a text in an `nc.int` field, an option the lock does not list, or a value nested deeper than RFC 0004 allows: `invalidValue` ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model), point 5). In TypeScript an `nc.int` is a `number`, so a value for it, or for an element of a set of ints, must be a safe integer, between −(2^53 − 1) and 2^53 − 1; any other number is refused with `invalidValue` ([RFC 0005, "Types for the app"](0005-schema-and-model-lock.md#types-for-the-app)). An `nc.date` takes only a day's `"YYYY-MM-DD"` string and an `nc.timestamp` only a valid `Date`, each in the years 1 to 9999; anything else, a `Date` for a day included, is refused with `invalidValue` ([RFC 0005, "Days and points in time"](0005-schema-and-model-lock.md#days-and-points-in-time)).
- a deprecated field or collection: `deprecated` ([RFC 0005, "Modifiers"](0005-schema-and-model-lock.md#modifiers));
- an inline file above 256 KiB: `fileTooLarge`, naming the limit ([RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file)). The other fields of the `write` are not written either. A stored file above 1 GiB is refused the same way earlier, by `space.files.add` ([Files](#files));
- an update, delete or restore of an object the copy does not hold: `notFound`. The format allows such a write ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)), but an app that writes to an id it cannot read has most likely a wrong id. This is a rule of the SDK, not of the format;
- a write into a space where this member may not write sealed changes, because it is a reader or no longer a member: `notAllowed` or `notMember` ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights));
- a write to a plugin field whose type and rule this member's core has not registered: `unknownType` (2026-11-12, NOC-232; [RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered));
- a write into a space of another model: `spaceOfAnotherModel` ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model)).

### Personal fields

A personal field is written like any other field. The SDK seals it under the key of the person it is about, which it finds from the schema's `person` ([RFC 0005, "Personal fields"](0005-schema-and-model-lock.md#personal-fields)):

- `person: "self"`: the object itself is the person.
- `person: "<link field>"`: the target of that link, as the copy holds it after this `write`'s own sets. A `write` that sets `assignee` and `notesAboutAssignee` together seals the notes under the new assignee's key.

The SDK holds the person keys of a space in memory only, fetched from the relay's person-key store on every connection, and writes none to the device ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).

A personal field whose `person` link is unset is refused with `noPerson` ([RFC 0005, "What the build checks"](0005-schema-and-model-lock.md#what-the-build-checks)): sealing it under no person would make it unerasable, and choosing a person would guess. A write of a personal field whose person has a person key this device does not hold yet is refused with `personKeyNotHeld`; the app can retry once sync has fetched the key (2026-11-12, NOC-255).

**How a personal field reads** (2026-11-12, NOC-244):

- **Erased.** A field whose person's key a shred erased, provisionally or for good, reads as unset, as if it held no value, and the read object names it in `$erased`, the names of its erased fields, as `$raw` names fields outside their kind. The view keeps no plaintext of it, so no index holds it ([RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext)). A provisional erasure keeps the key, but the field still reads as erased until a take-back ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)). An app that does nothing shows an empty field; an app that cares can say "erased". A distinct error on reading such a field was not taken: every read of a person's object would need error handling.
- **Its key not held yet.** A sealed value whose person key this device has not fetched yet reads as unset, not as erased, and the object reads again once the key arrives. A status that lists such fields was not taken: it describes a state that lasts only until the next fetch.
- **Two first keys.** When two devices create a person's key at once, the first person-key entry in the order chooses the key ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)), and values sealed under the other key can never be opened. They read as unset, a limit stated plainly. Re-sealing them under the chosen key, by the device that wrote them, was not taken for v1: a writer that changes values on its own is a design point of its own.

How an erasure is started, claimed and signed off belongs to the work-order RFC ([What this RFC does not cover](#what-this-rfc-does-not-cover)). Until it exists, the Rust SDK erases a person with `Db::erase` ([The Rust SDK](#the-rust-sdk); 2026-11-15, NOC-326), and the TypeScript SDK with the same calls in camel case (2026-11-21, NOC-428): `db.erasureRequest(object)` takes one of the person's objects as the SDK read it and gives an `ErasureRequest`; on a device of another account, `db.account.signOff(request)` gives `{ signOffs, notSigned }`; `db.erase(request, signOffs)` gives `{ shreds, skipped, notice }`, each shred `{ space, shred, provisional }` and each skipped space `{ space, reason }` with the reason `"noSignOff"`, `"notWriter"` or `"noKey"`; and `space.erasures.takeBack(shred)` gives the notice `takenBack`. The request and the sign-offs are their texts, as a pairing answer is: `String(request)` gives `ncdb-erase-1:…` and `String(signOffs)` gives `ncdb-sign-off-1:…`, and `nc.erasureRequest(text)` and `nc.signOffs(text)` read them back, checking only the prefix and the encoding. The errors are the Rust SDK's: `noPerson`, `notAllowed` and `invalidValue`.

**The same person in another space.** RFC 0005 gives a person a person id that the core carries over when the app records the same person in another space ([RFC 0005, "Identifying the person"](0005-schema-and-model-lock.md#identifying-the-person)), and this RFC says how the app says "the same person". `tx.create` takes the option `samePersonAs`, an object of the same person read from another space:

```ts
await support.write((tx) => {
  tx.create(model.customers, { name: "Anna Schmidt" }, { samePersonAs: annaInSales });
});
```

The SDK reads the person id from `annaInSales` and keeps it on the new object ([RFC 0005, "Identifying the person"](0005-schema-and-model-lock.md#identifying-the-person)). Without the option, a new person id is drawn. An erasure that names the person then reaches both spaces ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).

## Read and query

Every read is a query against the view on this device. It never waits for the network and never asks the relay for anything, also when the copy is empty or behind ([RFC 0006, "Reads never touch the network"](0006-local-view.md#reads-never-touch-the-network)).

### Get by id

```ts
const task = await project.get(model.tasks, taskId);
// { $id, $space, title: "Ship the SDK", status: "open", priority: 2, tags: ["docs"], dependsOn: [...] }
```

`space.get(collection, id)` returns the object as `nc.Infer` types it, or `undefined` when the copy holds no object with that id in that collection ([RFC 0005, "Types for the app"](0005-schema-and-model-lock.md#types-for-the-app)):

- every field optional; an unset field is `undefined`;
- a choice as the union of its options, and `nc.Unknown`, `{ unknown: rawValue }`, for an option the lock does not list yet: unknown options are common after an additive change, so the type makes the app handle them;
- a day as its `"YYYY-MM-DD"` string, and a point in time as a new `Date` on each read ([RFC 0005, "Days and points in time"](0005-schema-and-model-lock.md#days-and-points-in-time));
- a set as an array, in the order of its elements' canonical bytes; a link as the target's object id; many links as an array of ids;
- a reference as `{ space, id }`, the target's space id and object id, in the form `$space` and `$id` carry them. Its state is not part of the read object, so the object reads the same on every member of its space, and the SDK does not read the target: an app that wants it reads it with `space.get` in the target's space ([RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)).
- an inline file as `{ name, type, size, bytes }`: its name, `undefined` when it has none, its media type, its length in bytes and its bytes, joined from its blocks, as a `Uint8Array`. Every member that holds the change holds the bytes, so the read never waits ([RFC 0022, "How a field refers to a stored file"](0022-files-and-images.md#how-a-field-refers-to-a-stored-file)). A value that breaks RFC 0004's form of an inline file, such as one above 256 KiB from another member, reads as outside the field's kind, in `$raw` ([RFC 0004, "Inline files"](0004-merge-rules-basic-types.md#inline-files));
- a stored file as `{ id, name, type, size }`: its file id as 64 lowercase hex digits, its name, `undefined` when it has none, its media type and its length in bytes before padding. The file key never reaches the app ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)), and the read never waits for the bytes: they read through `space.files` ([Files](#files)).

In TypeScript an object id is a `string`: its 16 bytes as 32 lowercase hex digits, as the lock writes `model.id` ([RFC 0005, "The keys"](0005-schema-and-model-lock.md#the-keys)). An id can then be a map key, compared with `===`, and logged as it is, and one encoding serves both the lock and the ids. A base64url string, a `Uint8Array` and a branded string type were not taken. The Rust SDK keeps the 16 bytes as they are.

A space id has the same form in TypeScript: a `string` of 32 lowercase hex digits, its 16 bytes in order. `$space`, `space.id` and a reference's `space` read this way, and a write takes a space id this way: one rule for both ids, and a reference reads `{ space, id }` in one form.

An object id is unique in its space, not across spaces: a hostile member can create an id that exists in another space ([RFC 0002, "Object ids"](0002-change-and-log-format.md#object-ids)). So a single object is read through its space, and an object read from a query carries its space.

**What a read object carries beyond its fields.** Names that start with `$` are reserved for the core and never name a field ([RFC 0005, "Names"](0005-schema-and-model-lock.md#names)), so the SDK puts what it knows about the object there:

| Property | Meaning |
| --- | --- |
| `$id`, `$space` | The object id and the space id. |
| `$deleted` | `true` when the object is deleted. `space.get` returns deleted objects; queries do not ([Queries and indexes](#queries-and-indexes)). |
| `$moved` | `{ space }` when the object was moved to another space: the read gives the trace, `{ $id, $moved: { space } }`, and no fields ([Moving an object](#moving-an-object)). |
| `$conflicts` | The names of the fields that have conflicts, lost removals, or a link that is not **ok**. Empty when there are none. A reference is named for its conflicts only, never for its state, because a state is not a conflict and differs from member to member ([RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)). |
| `$raw` | The names of the fields whose value does not fit the field's kind, such as a text in an `nc.int` field written by a buggy member. Such a field reads `undefined`; `space.inspect` gives the raw value ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model), point 5). In TypeScript this includes an `nc.int` beyond −(2^53 − 1) to 2^53 − 1, which another member or the Rust SDK can write, and a set of ints holding such an element, as a whole; `space.inspect` gives such an int exactly, as a `bigint` ([RFC 0005, "Types for the app"](0005-schema-and-model-lock.md#types-for-the-app)). |

Values outside the kind come only from buggy or hostile members, and `$raw` still makes them visible (principle 3). Two other shapes were not taken. Every field wrapped as `{ value, conflicts }` in every read: most reads show values and conflicts are rare, so the `$conflicts` flag tells the app where to look and `inspect` gives the detail. A value outside the kind returned as it is, typed `unknown`: it burdens every read for a rare case.

### Conflicts, lost removals and link states

`space.inspect(collection, id)` returns everything RFC 0004 lets an app read about one object, per field ([RFC 0004, "Late changes stay identifiable"](0004-merge-rules-basic-types.md#late-changes-stay-identifiable)):

```ts
const detail = await project.inspect(model.tasks, taskId);
detail.fields.title;     // { value: "Ship the SDK", conflicts: [{ value: "Ship it", author, stamp }] }
detail.fields.tags;      // { elements: ["docs"], lostRemovals: { docs: [{ author, stamp }] } }
detail.fields.assignee;  // { value: personId, status: "deleted", conflicts: [] }
detail.collection;       // { value: "tasks", conflicts: [] }  (RFC 0004, two creates of one id)
detail.deleted;          // { value: false, conflicts: [] }
```

- **Basic values and single links:** `value` and `conflicts`, each conflict with its value, author member id and stamp. Conflicts whose value equals the winner's are left out, as RFC 0004 says.
- **Sets and many links:** `elements`, and per element its `lostRemovals`, each with author and stamp.
- **Links:** per target its `status`: `"ok"`, `"deleted"`, `"missing"`, `"wrongCollection"` or `"moved"`, the last with the `space` the target moved to ([RFC 0004, "Resolution"](0004-merge-rules-basic-types.md#resolution)).
- **References:** `value`, `conflicts`, and the state of the winning reference as `status`. A reference into the object's own space has a link's statuses, `"ok"`, `"deleted"`, `"missing"`, `"wrongCollection"` or `"moved"` with the `space`, the same on every member of the space. A reference into another space reads `"ok"`, `"notAccessible"` or `"missing"` ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves); [RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)); that state comes from the member's own copies, so it can differ from member to member and change without any change to the reference.
- **The object:** its collection and whether it is deleted, each a basic value with conflicts ([RFC 0004, "Two creates of one object id"](0004-merge-rules-basic-types.md#two-creates-of-one-object-id)).
- **A field outside the kind:** `{ raw: value }`.

`project.outcome(change, collection, id, field)` answers RFC 0004's `outcome(change, field)`: `"won"`, `"lost"` or `"replaced"` for a basic value, `"applied"`, `"lost"` or `"replaced"` for a set. These, and `value`, `conflicts`, `lostRemovals` and the statuses above, with **wrong collection** as `"wrongCollection"`, are RFC 0004's working names, made the public names here: they are plain words, and the RFCs and the FAQ already use them. Other names, such as `losers` for conflicts and `dangling` for missing, were not taken.

### The causal version of objects

An app that derives a result from objects, such as an agent's summary of a few notes, needs to know later whether the result still covers every change of its inputs, and whether two results each miss changes the other saw. A space hands out a causal version of objects for that, and compares two of them:

```ts
const inputs = [noteA, noteB];
const covers = await project.version(inputs);   // a string the app stores, opaque to it
await project.write((tx) => tx.create(model.summaries, { text, covers }));

// later, on this member or on another one
const now = await project.version(inputs);
await project.compare(summary.covers, now);      // "before": the notes changed since
```

- **`space.version(ids)`** gives the version of the objects with these ids in this space: of the changes in this copy of the space's log that write one of them, those that no other of them happened after, in RFC 0002's causal order ([RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies)). A change writes an object when it creates, updates, deletes or restores it, or holds any operation on one of its fields. An id this copy holds no change of adds nothing, so objects with no change give the empty version.
- **The version is a string** in TypeScript, and `Version` in Rust, whose text is the same string. The app stores it as text in the object it derives. Its text is `v1.` followed by base64url, without padding, of the space id's 16 bytes and the 32-byte ids of these changes, sorted by their bytes: 67 characters for one change. So the same read changes give the same text on every member, on every device and in both SDKs, and two equal texts are equal versions. A change a copy holds but cannot read yet counts like one it has not received (see "What it does not do" below), so an app compares versions with `space.compare`, not by their text. Apps store the text, so it is a format: a later form gets another prefix. The app reads nothing else from it.
- **`space.compare(a, b)`** answers how version `a` stands to version `b`: `"equal"` when both name the same changes; `"before"` when every change `a` names is one `b` names or happened before one of them, and they are not equal, so `b` holds changes `a` misses; `"after"` the other way round; `"concurrent"` when each names a change the other neither names nor follows, so each misses changes of the other; and `"unknown"` when this copy cannot tell, because it does not hold a change one of them names, or the walk between them needs a dependency the copy does not hold, a gap ([RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies)), or one of them names, or the walk must pass, a change the copy holds but cannot read yet. After sync the same call may answer. The answer depends only on the changes the copy holds, never on when they arrived, so two members that hold and can read the same changes answer the same (principle 2).
- **It refuses** a version of another space, and a text that is no version, with `invalidValue`.
- **Its cost.** The member computes a version from the dependencies it holds already: the change format, the log and what the relay sees do not change. It costs a walk of the log, which needs an index.


**What it does not do.**

- It covers the objects whose ids the app names, not the objects they link or reference: an app that derives from those as well names their ids too.
- It covers the changes this copy holds and can read. A change that has not reached the copy yet, or that the relay withholds ([RFC 0002, "What the relay can see, and what it cannot"](0002-change-and-log-format.md#what-the-relay-can-see-and-what-it-cannot)), is in no version the copy gives, so `"equal"` means equal in what both copies held.
- A change the copy holds but cannot read yet counts like one it has not received: one parked whole because it needs a newer core, or one rejected while it waits for its key ([RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes)). Which objects a change writes lies in its encrypted content, so a copy that cannot read the change cannot know them. Two copies of the same changes can then give different texts, until the one that cannot read the change gets the upgrade or the key; meanwhile `space.compare` answers `"unknown"` where it needs that change, and never a wrong order.
- It compares the changes two versions name, not the ids they were taken of: an app compares versions of the same ids.
- A version is one space's. An object moved to another space starts a new version there with the move, and the edits that reach its old space later ([Moving an object](#moving-an-object)) are in no version of the new space.
- Compaction, which a later RFC designs, moves old changes out of the log ([RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies)). Until that RFC says how a walk reaches the archive, a comparison that needs a change no longer in the log answers `"unknown"`.
- A version names its space id and the ids of changes, not their content. Every member that reads the object which stores it learns them, also a member of another space when the app stores it there.

Four other designs were not taken. A version vector per member grows with every key that ever wrote in the space, which RFC 0002 rules out for changes for the same reason ([RFC 0002, "A late change stays identifiable"](0002-change-and-log-format.md#a-late-change-stays-identifiable)). The clock of the newest change cannot tell two concurrent results apart. A hash of the objects' content says neither which result came first nor whether one saw the other's changes. The heads of the whole space would make every result look stale after any change elsewhere in the space.

### Who wrote a change, and an object's history

Every change is signed by its author's member key ([RFC 0002, "Author and author sequence"](0002-change-and-log-format.md#author-and-author-sequence)), so the copy knows who wrote each one. An app that shows who created a ticket, or what happened to it and by whom, reads that instead of a field the app writes itself, which any writer could set to anyone:

```ts
const result = await project.write((tx) => tx.update(model.tasks, taskId, { status: "done" }));
const who = await project.author(result.change);
// { id, account, kind: "device", current: true }

const page = await project.history(model.tasks, taskId, { take: 20 });
// { items: [{ change, author, at, action: "update", fields: ["status"] }, ...], cursor, hasMore }
const more = await project.history(model.tasks, taskId, { take: 20, after: page.cursor });
const first = await project.history(model.tasks, taskId, { order: "oldest", take: 1 }); // who created it
```

```rust
let who: Option<Author> = project.author(&result.change).await?;
let page: Page<HistoryEntry> = project.history("tasks", task, HistoryOptions { take: 20, ..HistoryOptions::default() }).await?;
```

- **`space.author(change)`** returns the member that signed the change with this id in this space, as an `Author`: `id`, its member id; `account`, its account's fingerprint; `kind`, `"device"`, `"agent"` or `"subAgent"`; `parent`, for a sub-agent, the member id of the agent that signed its certificate; and `current`, whether it is a member of the space in this copy's state now. The same names as `members.list()` gives, from the member's certificate in the membership entry that added it ([Invitations and members](#invitations-and-members); [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)). It answers `undefined`, `None` in Rust, when this copy holds no change of this space with that id whose signature it verified. A control change has an author too. A text that is not 64 lowercase hex digits fails with `invalidValue`; in Rust a `ChangeId` is parsed before the call.
- **A removed member stays named.** Compaction must keep every control change of a space, forever ([RFC 0008, "What this RFC does not cover"](0008-membership.md#what-this-rfc-does-not-cover)), so the membership entry that added a member, with its certificate, stays in the log after the member is removed. `space.author` answers for its changes as for any other, with `current: false`.
- **`space.history(collection, id, options)`** returns a page of the changes that wrote the object, each as a `HistoryEntry`: `change`, the change id; `author`, an `Author` as above; `at`, the time of the change's clock ([RFC 0002, "The clock"](0002-change-and-log-format.md#the-clock)), a `Date`, `Timestamp` in Rust; `action`, `"create"`, `"update"`, `"delete"` or `"restore"`; and `fields`, the names of the fields the change wrote to the object, in the lock's order. A change writes the object as [The causal version of objects](#the-causal-version-of-objects) says. Its action is `"create"` when it creates the object, `"delete"` or `"restore"` when it deletes or restores it, and `"update"` when it only writes fields.
- **Its order** is RFC 0004's stamp order, with the change id in place of the operation id: by the change's clock, then the author member id, then the change id, as bytes ([RFC 0004, "Tie-break"](0004-merge-rules-basic-types.md#tie-break)). `order: "newest"`, the default, starts with the latest change; `order: "oldest"` with the first, the one that created the object. A change's clock is higher than that of every change its author had seen, so a change always comes after the changes it saw. Every member that holds the same changes gives the same history, in the same order, whenever they arrived (principle 2).
- **Its page** follows a query's: `take`, 50 by default and at most 1000, a larger one failing with `invalidValue`; `after`, the `cursor` of the page before; and `hasMore` ([Queries and indexes](#queries-and-indexes)). A cursor of another object's history, or of the other order, fails with `invalidValue`. In Rust, `HistoryOptions { take, after, order }` holds the options, a plain struct with `Default`, and `HistoryOrder::{Newest, Oldest}` the order.
- **The history is an index, not the log.** The fold writes one row for each change it folds into the object: its change id, clock, author and action, and the ids of the fields it wrote. A read pages that index in order, as every read does ([GENESIS.md, principle 6](../../factory/GENESIS.md#principles-in-priority-order)), and never decrypts the log. Like every table beside the log, it is rebuilt from the frames ([RFC 0002, "On a member"](0002-change-and-log-format.md#on-a-member)).
- **What it follows the fold in.** A change parked whole is not in the history, and a change rejected leaves it, as a late control change un-folds it, since neither changed the object ([Subscribe](#subscribe)). An operation the copy parked, on a field its lock does not know, is not in `fields`; it joins them when an upgrade folds it. A change whose only operations on the object are parked is not in the history until then. An object moved to this space starts its history here with the move; its edits before the move stay in the old space's history, on the trace ([Moving an object](#moving-an-object); [RFC 0016](0016-moving-an-object.md)).
- **An object with no history.** An object this copy holds no change of in that collection gives an empty page, as `space.get` answers `undefined` for it.

**What it does not say.**

- **The author is the member key that signed.** It says which member, and through its certificate which account, signed the change: not which person sat at the device, and not whether an agent acted on a person's word. A member key restored from a backup or copied to a second device signs as the same member; the space status reports that as an equivocation ([Sync and status](#sync-and-status)).
- **`at` is the author's clock.** It is when the author's device says it wrote the change, raised past every change it had seen, never checked by anyone: a device whose clock runs ahead writes changes that read as later than they were ([RFC 0002, "A late change stays identifiable"](0002-change-and-log-format.md#a-late-change-stays-identifiable)).
- **No values.** An entry names the fields a change wrote, not the values it wrote to them. Which value won is the object's, and `space.inspect` gives the values that lost ([Conflicts, lost removals and link states](#conflicts-lost-removals-and-link-states)). An index of values would be one more copy of content the core keeps, which an erasure would have to reach, and a value of rich text is a list of updates, not a value to show.
- **The changes this copy holds.** A change that has not reached the copy, or that the relay withholds, is not in the history ([RFC 0002, "What the relay can see, and what it cannot"](0002-change-and-log-format.md#what-the-relay-can-see-and-what-it-cannot)).
- **Compaction.** Compaction is not built, so no change leaves the log, and the history holds every folded change. Compaction moves history into a signed archive instead of dropping it, so who changed what stays provable ([GENESIS.md](../../factory/GENESIS.md#what-we-build)); the compaction RFC says how `space.history` reaches the changes it moves.
- **An erased person.** An erasure destroys the person's key, which reaches the values of personal fields ([Personal fields](#personal-fields)). The history holds no values, and an author is a member, not a person, so an entry stays as it was: that a personal field was written, and by whom, outlives the erasure, as the audit trail does.

Four other designs were not taken. A field `$author` or `$createdBy` on every read object cannot say who changed an object that many members wrote, and the first page of the oldest order gives who created it. The values each change wrote, in each entry, are what "No values" above rules out. A history read from the log on each call decrypts every change of the space for one object, which principle 6 rules out. A history across a member's spaces, on `db`, has no order every member shares, since members hold different spaces.

### Queries and indexes

A query names a declared index, fixes its equality prefix and asks for a page ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)). The model gives every declared index a handle:

```ts
const query = model.tasks.indexes.byStatusPriority.where("open").take(50);
const page = await db.find(query);       // { items: Task[], cursor, hasMore }
const more = await db.find(query.after(page.cursor));
const firstFive = await db.find(model.tasks.indexes.byPriorityDesc.take(5));
```

A query is written from handles of the model and passed to `db.find`: it is the chain RFC 0001 shows for views, TypeScript checks the equality values against the index, and a view will be queried the same way. An options object, `db.find(model.tasks, { index: "byStatusPriority", equal: ["open"], limit: 50 })`, was not taken.

- `.where(...values)` fixes the index's `where` fields, one value each, in their order, no more and no fewer, with `null` for an unset field, since the equality prefix is written `k IS ?` ([RFC 0006, "Declared indexes and ordered pages"](0006-local-view.md#declared-indexes-and-ordered-pages)); TypeScript checks the count and the types ([RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes)). `.equal(...values)` is the same call, for an index declared as `nc.index(fields, { equal })` ([RFC 0018, "Named equality and order in an index"](0018-model-api-for-placement.md#r3-named-equality-and-order-in-an-index)).
- `.take(n)` sets the page size, 50 by default and at most 1000; a larger `n` fails with `invalidValue`, in both SDKs (2026-11-12, NOC-274).
- `.after(cursor)` starts after a page's cursor. A cursor from another model, or another index, fails with `cursorOfAnotherModel`, and the app starts from the first page ([RFC 0006, "Ordered pages"](0006-local-view.md#ordered-pages)).
- `db.find(query)` returns `items` in index order, the `cursor` after the last item, and `hasMore`. Every item carries `$space`, because an index spans every space of the member ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives)).
- Queries skip deleted objects, and the index does not hold them; `space.get` returns a deleted object with `$deleted: true`. An app almost never lists deleted objects, and filtering in the app reads rows it throws away. A deletion can be undone ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)), so `get` still finds the object to restore it. Returning deleted objects from queries, flagged, with the app filtering, was not taken.
- A view, once the computed-fields RFC designs it, is queried the same way: `model.tasks.views.ready.take(50)`, as RFC 0001 shows.

There is nothing else: no filter on a field outside the index's `where` fields, no sort of the app's choosing, no raw SQL. An app that needs another filter declares another index, or a computed field and a view ([GENESIS.md, principle 6](../../factory/GENESIS.md#principles-in-priority-order)). A filter on any field needs a scan, which principle 6 rules out. Raw SQL against the view could scan, and read the merge state and the log ([RFC 0006, "Declared indexes and ordered pages"](0006-local-view.md#declared-indexes-and-ordered-pages)).

**A query in one space.** An index ends with the space id and the object id ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)), so it cannot fix the space: "the open tasks of Project A" is no query such an index allows, and an app needs it on its first screen. So an index option, `scope: "space"`, puts the space id first, and `space.find(query)` fixes it:

```ts
// in the schema: indexes: { openByPriority: nc.index({ where: ["status"], orderBy: ["priority"], scope: "space" }) }
const mine = await project.find(model.tasks.indexes.openByPriority.where("open").take(50));
```

RFC 0005 states the option and its key in the lock ([RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes)), and RFC 0006 the index's columns ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)). Two options were not taken. No query per space, with the app filtering the cross-space page in memory, reads rows it throws away, which principle 6 rules out. Every index per space, with `db.find` querying each space and merging, loses the page across spaces in one range lookup, which is why RFC 0006 keeps one database per member.

**What a page does not promise,** as RFC 0006 says: a row that changes its indexed values between two pages may appear twice or not at all; there is no snapshot over many pages. A cursor holds plaintext field values, never leaves the device in the SDK's design, and prints as `[redacted]`; an app that puts it in a URL makes a copy the core cannot erase.

### Parked data, rejected changes and gaps

What the copy holds but does not show is reported per space, in `space.status` ([Sync and status](#sync-and-status)): the parked changes and operations with their reasons and the highest model version they need, counted apart for "another model" ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model), point 6), the rejected changes with their reasons ([RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes)), and the gaps. A read never includes them, and the report lets an app say "Some data needs a newer version of this app" instead of hiding it.

## Subscribe

Subscriptions re-run what an app reads when a fold touches it. They react to what arrived and never cause a network request ([RFC 0006, "Folding"](0006-local-view.md#folding), step 6).

```ts
const stop = db.subscribe(model.tasks.indexes.byStatusPriority.where("open").take(50), (page) => {
  render(page.items);
});

const stopOne = project.subscribe(model.tasks, taskId, (task) => show(task));

const stopChanges = db.changes.subscribe(({ space, collection, ids, origin }) => {
  // ids only: never values (RFC 0006); origin is "local" or "remote"
});

stop();
```

- **`db.subscribe(query, listener)`** calls the listener with the query's page at once, and again after every fold that touched an object of the query's collection whose page may change. It passes the whole page, never a diff, so a listener cannot miss a step. Folds of one page of changes call it once ([RFC 0006, "Many changes"](0006-local-view.md#many-changes)). `space.subscribe(query, listener)` does the same for a query in one space.
- **`space.subscribe(collection, id, listener)`** follows one object: the listener gets it as `space.get` returns it, or `undefined`.
- **A subscription does not follow a reference's target.** It re-runs when the referencing object changes, not when the target arrives, changes or is deleted, and not when the member joins or leaves the target's space, so a fold in one space never calls the listeners of another. An app that shows the target subscribes to it in the target's space ([RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)).
- **`db.changes.subscribe(listener)`** is the change event: after each fold, the space, collection and ids it touched, and whether the change was this member's own write. It carries ids, never values, as RFC 0006's notification does, so an adapter or an agent's wake-up logic reads the objects itself.
- Every `subscribe` returns a function that stops it, like `db.durability.subscribe` ([RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)).
- **Why whole pages.** Re-running the page is what RFC 0006's notification is for, and an app that gets the whole page cannot apply a diff wrongly. Only a stream of changes, with the app re-reading, was not taken: every app would write the same loop.
- **Un-folding is a change too.** When a late control change rejects a change that was folded, the fields it touched are folded again ([RFC 0006, "Control changes and changes that wait for them"](0006-local-view.md#control-changes-and-changes-that-wait-for-them)), and the listeners of those objects are called like after any fold. The app sees a value go back; `space.status` says why.

## Spaces and members

### Spaces

```ts
const project = await db.spaces.create();           // writes the genesis, offline if need be
const same = await db.spaces.get(project.id);
const all = await db.spaces.list();                 // [{ id, role, joining, model: "ours" | "another" | null }]
const stop = db.spaces.subscribe((all) => showSpaces(all));
const left = await project.leave();
left.notice; // { code: "spaceLeft", text: "This member keeps its copy of everything it received before now. Until an admin rotates the space key, the others write under a key it still holds." }
```

- **`db.spaces.create()`** writes the space's genesis and the creator's own key envelope, on the device, offline if need be ([RFC 0008, "The first change of a space"](0008-membership.md#the-first-change-of-a-space)). The creator is the space's first admin. The space id is derived from the creator and a nonce, so the app does not choose it. A relay that does not let this member create spaces answers `not_allowed` when the genesis is pushed ([RFC 0007, "The errors"](0007-relay.md#the-errors)); the space keeps working locally, and `space.status` reports the refusal.
- **A space has no name in the SDK.** The genesis holds no name, because a name is content the relay must not read ([RFC 0008, "What it names"](0008-membership.md#what-it-names)). The app keeps names in its own model, for example a `projects` collection with one object in each project's space: an app already models what a project is, and its name belongs there. A reserved core collection in each space, such as `$space` with `name` and `description`, was not taken: it would not be in the app's lock, so RFC 0002's fold would park it as unknown. Names can come later as an addition.
- **`space.leave()`** writes a removal of the member itself ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)). The SDK refuses with `lastAdmin` when this member is the space's last admin, as RFC 0008 requires; it cannot prevent two admins from leaving at the same time ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)). It returns a notice, as every call that changes who can read does: `spaceLeft`, "This member keeps its copy of everything it received before now. Until an admin rotates the space key, the others write under a key it still holds." (2026-11-11, NOC-219). A member that leaves must not know the next key, so it does not rotate; until an admin rotates, the space stays on a generation the leaver holds, and `space.status` reports it as exposed ([RFC 0008, "Two removals that rotate the key at once"](0008-membership.md#two-removals-that-rotate-the-key-at-once)). The shorter text "This member keeps its copy of everything it received before now." was not taken: it would leave out the limit that lasts until the rotation.
- **`db.spaces.subscribe(callback)`** follows the space list, in the shape of the other reports: it calls the callback with the current list at once, then with each new list when a space is added, left or removed, or its role changes, for example when another device shares a space with this member (2026-11-12, NOC-241). It returns a function that stops it. Not taken: a `spaceAdded` notice, which would cover only one of these changes, and polling `db.spaces.list()`.
- **A space being joined** is listed by `db.spaces.list()` and `db.spaces.subscribe()` from the moment the relay names it in `welcome` or `added`, and reported as joining, until the copy holds its genesis and a space key that opens the genesis's `model.id` ([RFC 0006, "A space being joined"](0006-local-view.md#a-space-being-joined)). Its entry has the space id, the member's role once a membership entry of it has been folded and none before, `joining: true`, and `model: null`, since the genesis carries the `model.id` sealed; every other entry has `joining: false` and its model (Carsten, 2026-11-29, NOC-654). A model `"joining"` beside `"ours"` and `"another"`, or a separate state field with an enum of its own, was not taken: a joining space has no model yet, and `joining` keeps `model` meaning only the model. `db.spaces.subscribe` calls the callback when the space starts joining and again when it opens. A space the member is removed from before it opens leaves the list, and the callback is called then: once the relay answers `not_member` or `removed_member` for it, or the copy folds the member's removal, the space can never open on this device (NOC-706). A space the member is removed from after it opened stays listed, with no role, until this device discards its copy ([Discarding a space's copy](#discarding-a-spaces-copy)). `db.spaces.get` answers `notFound` for it until it opens, as for a space the copy does not hold; from then on the handle works, with content that grows as the first pull folds, and `space.status()` reports `initialSyncComplete: false` and `behind` ([Sync and status](#sync-and-status)). The SDK reads the space's control changes before its log ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)), so with a relay that answers, the joining lasts about one request; offline, or with an older relay, it lasts until the pull reaches the member's key envelope. Leaving a joining space out of the list until it opens was not taken: an app could not tell a space it is joining from one it does not have, for minutes on a long space. A handle with empty pages while joining was not taken either: every read path would have to accept a space with no model.
- **Deleting a space** that synced, for every member and at the relay, is not defined by any RFC yet ([RFC 0008, "What this RFC does not cover"](0008-membership.md#what-this-rfc-does-not-cover)), so the SDK offers no call for it. A member that left a space or was removed from it deletes its own copy with `space.discard()` ([Discarding a space's copy](#discarding-a-spaces-copy)).

### Discarding a space's copy

```ts
const left = await project.leave();
// ...once a relay confirmed the leave:
const discarded = await project.discard();
discarded.notice.code; // "spaceDiscarded"

const db = await nc.open({ model, lock, relay, path, discardWhenRemoved: true }); // or let the SDK do it
```

A member that leaves a space or is removed from it keeps its copy ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)). `space.discard()` deletes that copy from this device. An app calls it when the person, or an agent's owner, takes a member out of a space and the member should no longer read it either.

- **`space.discard({ discardUnconfirmed })`** deletes this device's copy of one space: its log, its rows in the view and their indexes, the space key generations the member holds for it, the stored files it keeps of it, and every record the core keeps of it on the device. It returns the notice `spaceDiscarded`, whose text reads "This device no longer holds its copy of this space. This is no proof that the data is gone: what was read, copied or exported before stays where it went." It writes nothing to the relay or to any log, so no other member learns of it. The space then leaves `db.spaces.list()`, `db.spaces.subscribe` calls its callback, and the handle and `db.spaces.get` answer `notFound`, as for a space the copy never held. Deleted rows are overwritten and the WAL is truncated, as after a shred ([RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext)).
- **Which spaces it discards.** A space this member left, once a relay confirmed the leave; a space this member was removed from, once the copy folded the removal; and a space that never reached a relay. A space that reached a relay and that this member still belongs to is refused with `notAllowed`: deleting a synced space for every member is not defined, and the next sync would pull the space back.
- **What it may lose.** A space that holds changes of this member that no relay confirmed is refused with `invalidValue`, and nothing is deleted, unless the app passes `discardUnconfirmed: true`, as [Deleting a database](#deleting-a-database) does. A change the relay refused counts as unconfirmed, and so does a write above the cutoff of this member's removal, which no member accepts ([RFC 0008, "A member removed while offline who keeps writing"](0008-membership.md#a-member-removed-while-offline-who-keeps-writing)). A space that never reached a relay is discarded with everything it holds, without the option, so that an app throws away a failed import before it syncs. A leave that no relay confirmed is never discarded, whatever the option says: the member would stay in the space at the relay, and the next sync would bring the space back. `space.discard()` fails with `invalidValue` until the leave is confirmed.
- **On its own.** With `nc.open({ discardWhenRemoved: true })`, `OpenOptions::discard_when_removed(true)` in Rust, the SDK discards a space as `space.discard({ discardUnconfirmed: true })` would, once both the copy and the relay show that this member is out of it: the copy has folded its removal, or the leave, and the relay has answered `removed_member` or `not_member` for the space. A space removed while it was still joining is discarded the same way. `db.spaces.subscribe` reports each discard. The option is off by default, because without it a removed member keeps reading its copy, and turning it on for every app would change how spaces behave without the app asking ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). Discarding on the fold alone was not taken: a removal's verdict can still flip when a concurrent removal arrives ([RFC 0008, "Two admins who remove each other"](0008-membership.md#two-admins-who-remove-each-other)). A discard that turns out wrong loses nothing that a relay confirmed: a member that is still in the space joins it again from the relay, as a new member does ([Spaces](#spaces)).
- **A member added again** after a discard joins the space afresh, as a new member does, and holds only what its new key envelopes open ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)).
- **What a discard does not do.** It is no erasure and no proof. What the member read, copied or exported before stays where it went. A device that never comes back online, or a modified client, keeps its copy ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). It leaves no record, on the device, at the relay or with the other members, so an erasure audit keeps listing the member as `missing` for a shred it never acknowledged ([Erasures](#erasures)). Flash storage may keep old blocks that SQLite cannot reach ([RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext)). Not taken: a record of the discard that the app can read, which would be a new on-disk format and proves nothing to anyone else; and a signed statement to the other members, which a removed member can no longer write and which would prove nothing either.

### Invitations and members

```ts
// On the joining member, a device or an agent:
const invitation = await db.invitation();   // public: member id, public keys, certificate, fingerprint
invitation.member === db.member;             // its member id, known before any space holds it
send(invitation.toString());                 // the app carries it to an admin

// On an admin of the space:
const added = await project.members.add(nc.invitation(text), { role: "writer" });
added.notice;  // { code: "memberAdded", text: "The new member reads the whole history of this space." }

const lowered = await project.members.setRole(memberId, "reader");
lowered.notice; // { code: "roleSet", text: "A member whose role was lowered keeps its copy of everything it received before now." }
const removal = await project.members.remove(memberId);
removal.notice; // { code: "memberRemoved", text: "The removed member keeps its copy of everything it received before now." }
const members = await project.members.list(); // [{ id, account, linkedTo, kind, role, self }]
```

- **An invitation is the joining member's public identity.** `db.invitation()` returns its member id, its two public keys, its member certificate and its account's fingerprint. Nothing in it is secret, and no key bytes reach the app ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)). The app carries it to an admin by any channel: a link, a QR code, a message. `invitation.toString()` gives its text form, `ncdb-invite-1:` and base64url of a fixed binary layout, and `nc.invitation(text)` reads it back; a text that does not follow the layout fails with `invalidValue` ([RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation)). One hop is enough, since nothing in it is secret, and it is what RFC 0003 and use case 3 show, `members.add(invitation, { role })`. Two hops, with the admin creating an invitation that the joining member accepts, would cost two trips through the app's channel; a mailbox at the relay that carries invitations would change RFC 0007 and let the relay see who is about to join which space. Neither was taken.
- **A member knows its own id before it is added.** `db.member` gives this database's member id as soon as the database is open, before any space holds the member, a sub-agent's database included, and `invitation.member` gives the same id on the invitation `db.invitation()` returns; an invitation read with `nc.invitation(text)` leaves it unset, as it leaves `fingerprint`. It is the id `members.list()` shows once an admin added the member, so a tool can show which member it runs as from the start (2026-11-29, NOC-661). Offering only one of the two was not taken: an agent added by pairing may never build an invitation, and a later command that only opens the database no longer holds one.
- **`members.add(invitation, { role })`** checks the certificate, writes the membership entry and the new member's key envelope, and returns a notice ([RFC 0003, "Sharing a space key with a new member"](0003-keys-and-cryptography.md#sharing-a-space-key-with-a-new-member)). `role` may be left out for an agent, which then joins as `"writer"` ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)); for a device it is required. `members.add` also takes a list of invitations, which writes one entry and one envelope per member, so that an app adds several members to a space in one call. That is plain batching. It is not atomic: the SDK adds the members in turn and stops at the first invitation that fails, with that invitation's error; the members added before it stay, each invitation is checked only when its turn comes, and a call that succeeds returns the last invitation's notice (2026-11-14, NOC-313). All or none, which checks every invitation first and writes all of them in one change, was not taken: the Rust SDK adds one member per change.
- **No group object.** The SDK keeps no list of members of its own, because groups are not part of the design ([RFC 0008, "Groups"](0008-membership.md#groups)). A group list stored on the admin device that made it would be lost with that device, and other admins could not see it.
- **An account new to this device** fails with `unknownAccount`, which carries the account's fingerprint, until the app passes `{ role, fingerprint }` after a person compared it, the way messaging apps compare safety numbers ([RFC 0010, "The fingerprint"](0010-accounts.md#the-fingerprint)). Both SDKs compute it the same way: over the account's recovery key, or over its account key while its certificates carry no statement, as for an account a database drew before accounts were built. The database remembers each account whose fingerprint a person confirmed, in the table `confirmed_accounts` of its SQLite file ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives)), so a later add of a member of that account needs no fingerprint: a person compares once. Remembering nothing, with the app passing the fingerprint every time, was not taken.
- **What `members.add` refuses,** with nothing written: a certificate that does not hold, with `invalidCertificate`, a code of its own because a person may need to see it, as it can mean a forged invitation; and a member that is already a member, with `alreadyMember`. A former member is no error: the SDK rotates the space key first and then adds it, as RFC 0008 requires when a right a member lost is granted again ([RFC 0008, "A member demoted and raised again"](0008-membership.md#a-member-demoted-and-raised-again)).
- **`members.setRole(memberId, role)`** raises or lowers a role; **`members.remove(memberId)`** removes a member and rotates the space key, as RFC 0003 requires. Both write a cutoff ([RFC 0008, "The cutoff"](0008-membership.md#the-cutoff)), and both return a notice: `memberRemoved` for `remove`, and `roleSet` for `setRole`, whose text says that a member whose role was lowered keeps its copy of everything it received before now (2026-11-11, NOC-203). Returning nothing from `setRole` was not taken: lowering a role changes who can write or administer, and every such call returns a notice. Re-granting a right a member lost rotates first ([RFC 0008, "A member demoted and raised again"](0008-membership.md#a-member-demoted-and-raised-again)). Any member may lower its own role, as [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) allows; only an admin may raise a role, change another member's role or remove another member, and others get `notAllowed` (NOC-453; [decision](../../factory/decisions/2026-11-23-NOC-453-any-member-may-lower-its-own-role.md)).
- **Roles** are `"reader"`, `"writer"` and `"admin"`, RFC 0008's working names, made the public names here: they say what the role may do, and RFC 0008 and the FAQ use them. `"viewer"`, `"editor"` and `"owner"` were not taken; "owner" suggests one person, while a space has many admins.
- **`members.list()`** returns each current member's id, its account fingerprint, the fingerprint of the account that one is linked into when the database knows the link (`linkedTo`, else none; [RFC 0010, "Linking accounts drawn per database"](0010-accounts.md#linking-accounts-drawn-per-database); 2026-11-13, NOC-307 A1), its `kind` (`"device"`, `"agent"` or `"subAgent"`, from its certificate), its role, and whether it is this member. Every member is visible, an agent included ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). The id is what `setRole` and `remove` take, so an app names a member by the list it shows, not by an invitation it would have to keep (2026-11-11, NOC-203). It is 64 lowercase hex digits, as an object id is 32: a hash of the member's two public keys, which every invitation carries, so it shows no secret, and an app can store it and send it to another device (2026-11-13, NOC-298). An opaque handle that only the database that made it accepts was not taken: removing a member from another device would not work. A removed member is not listed; listing it with no role, as `spaces.list()` does for a space the member left, was not taken.
- **A sub-agent's parent.** `members.list()` gives a sub-agent the member id of the agent that signed its certificate, which the certificate holds ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)): `parent?: string` in TypeScript and `MemberInfo.parent: Option<MemberId>` in Rust, absent or `None` for devices and agents (2026-11-30, NOC-684 A).
- **Notices.** Every call that changes who can read or write returns a notice: `{ code, text }`, the text in plain English for the developer, saying what the change does not do ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)). A notice's code is named by the call that returns it: `memberAdded` for `members.add`, `memberRemoved`, `roleSet`, `spaceLeft`, `adHocSpaceCreated`, `erased`, and so on as calls come. Apps match on the code, and it stays the same when its text is reworded later; a code named by what the text says, such as `readsWholeHistory`, was not taken, because a reworded text could make it read wrong. The SDK ships no text for end users ([RFC 0006, "What developers and their users read"](0006-local-view.md#what-developers-and-their-users-read)).

**What membership calls do not do,** stated as their notices state it: a removed member keeps its copy; a revocation does not take back what a member read; a member that has not seen a removal treats the removed member as it was until the removal reaches it; and until a merge rotation lands, members may write under a key generation a removed member holds ([RFC 0008, "Two removals that rotate the key at once"](0008-membership.md#two-removals-that-rotate-the-key-at-once)).

**Outcomes that change later.** A grant concurrent with a removal of the same member loses, and the SDK shows it as a lost grant ([RFC 0008, "Concurrent add and remove of one member"](0008-membership.md#concurrent-add-and-remove-of-one-member)). `space.status` lists lost grants, and `members.list()` shows the role that resulted, not the one asked for.

### Erasures

```ts
const erasures = await project.erasures.list();
// [{ shred, state: "final" | "provisional" | "takenBack" | "waiting",
//    performer: { id, account }, signOff: account,
//    members: [{ id, account, current, acknowledged: "deleted" | "seen" | "missing" }] }]
```

**`space.erasures.list()`** is the audit of the space's erasures: for each one, which members confirmed that they deleted their copy of the person key, which only saw it, and which never answered ([RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement); 2026-11-12, NOC-246). It is shaped like `members.list()`, a call on the space that returns plain values, and names members the same way, by id and account fingerprint.

- **`shred`** is the change id of the erasure's shred entry. The app matches its own erasure by it; `Db::erase` returns the same id in each `ErasedIn` of its `shreds`.
- **`state`** is `"final"` for a shred, or a provisional shred a decision finalized; `"provisional"` for a provisional erasure until a decision ends it; `"takenBack"` for one its account took back, which destroyed nothing ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)); and `"waiting"` for a shred whose causal past this copy does not hold whole yet, which has no effect until sync fills the gap and then moves on to one of the other three states, or leaves the list when it is rejected. A waiting erasure has no timeout ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted); 2026-11-20, NOC-392).
- **`performer`** is the member that performed the erasure, with its account's fingerprint, and **`signOff`** the fingerprint of the account that signed it off ([RFC 0008, "Shred entry"](0008-membership.md#shred-entry)).
- **`members`** lists every member that could have held the key: the members in the state of the shred's causal past, and any member that acknowledged it later. **`current`** says whether it is still a member, and **`acknowledged`** whether it acknowledged `"deleted"`, only `"seen"`, or nothing yet, `"missing"`. A removed device that kept the key and never came back is listed as missing, which is what the audit is for ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). A waiting erasure lists no members: they are those of the causal past this copy lacks, and no member acknowledges a shred before it has its verdict.
- **Every member may call it**, a reader too: RFC 0008 names auditors among the readers.

Not taken: a field of `space.status`, which the SDK recomputes after every fold while the audit is read now and then; an audit across spaces by person, database-wide, which needs the mapping from a person id to its person-key ids and comes with the work-order RFC; current members only, which hides a removed device that kept the key; every member the space ever had, which lists members removed before the person key existed; and the person's object ids on each erasure, which wait until personal fields map a person to its keys, and can then be added without breaking an app.

### Sub-agents and ad-hoc spaces

```ts
// The parent agent:
const { space: adhoc, notice, copies } = await db.spaces.createAdHoc({ copy: [taskA, taskB], personal: false });
await adhoc.members.add(subAgentInvitation, { role: "writer" });
const copyOfTaskA = copies[0].copy; // later: await adhoc.copyOf(project.id, taskA.$id)
const result = await adhoc.get(model.tasks, copyOfTaskA);
await project.update(model.tasks, taskA.$id, { status: result.status });
```

- **`db.spaces.createAdHoc({ copy, personal, local })`** creates a space with a fresh key and copies the given objects into it as new objects ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)). Personal fields are not copied unless `personal: true` ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)), and then the ad-hoc space gets a person key of its own for the person (2026-11-15, NOC-320 Q8). `local: true` keeps the space off the relay, for a sub-agent on the same machine. Both come later: until their own tickets, the SDK refuses them with `notAllowed` (2026-11-15, NOC-320 Q3). The notice says that the space limits what the sub-agent can decrypt, not what a process running as the same user can read. `copy` takes the objects the SDK read, as `space.get`, `find` and `subscribe` give them: the SDK knows each one's collection, which a read object does not carry, and refuses any other object, a spread of one too, with `invalidValue`. The call gives `{ space, notice, copies, clearedLinks, pluginFieldsNotCopied }`: `copies` is `[{ source, copy }]`, each source's id and its copy's in the order of `copy`, and the two counts are the Rust SDK's `cleared_links` and `plugin_fields_not_copied` (2026-11-16, NOC-351 T1, T2). Plain `{ collection, id }` pairs in `copy` were not taken: more to type, and the objects at hand are the ones read. A copied edge gets the id its ends in the ad-hoc space derive, each end naming its target's copy when that target was copied too and the source otherwise (2026-11-29, NOC-649 Q1 A), and two edges whose copies would be one are refused with `invalidValue` ([RFC 0018, "Unique per pair"](0018-model-api-for-placement.md#unique-per-pair); 2026-11-29, NOC-622 Q4 A). A copied reference names its target's copy in the ad-hoc space when that target was copied in the same call, as a move writes references among the objects it moves ([RFC 0018, "When the source or the target moves"](0018-model-api-for-placement.md#when-the-source-or-the-target-moves)), and is cleared and counted in `clearedLinks` otherwise, as a link is, so that no id of a space the sub-agent was not given reaches it (2026-11-29, NOC-676 C).
- **A sub-agent** opens its own database with `nc.open({ model, lock, subAgent: true })`; its invitation carries no certificate, and the parent's `members.add` signs one with the parent's member key ([RFC 0008, "What this RFC uses from RFC 0003"](0008-membership.md#what-this-rfc-uses-from-rfc-0003)).
- **The source of a copy.** RFC 0003 says the copies "keep a reference to their source". The parent's SDK keeps the mapping locally, which is all the parent needs to write results back; the sub-agent never learns the source's id. `adhoc.sourceOf(copy)` gives `{ space, id }` of the copy's source, and `adhoc.copyOf(sourceSpace, source)` the copy's id, each `undefined` on any database but the parent's (2026-11-16, NOC-351 T3).
- **In the browser** a database is a device, which may create an ad-hoc space but not add a sub-agent (2026-11-15, NOC-320 Q2). The browser SDK has `createAdHoc`, `sourceOf` and `copyOf`; `subAgent: true` comes with the SDK in Node.js, where agents run (2026-11-16, NOC-351 T4).
- **Deleting the ad-hoc space** is a local deletion while it stayed local: `adhoc.discard()` discards it as a space that never reached a relay ([Discarding a space's copy](#discarding-a-spaces-copy)), and comes with `local`. A synced one waits for the RFC that deletes spaces (2026-11-15, NOC-320 Q9).

### Moving an object

```ts
const moved = await personal.move([note], shared);
moved.notice;       // { code: "objectMoved", text }, the text RFC 0016 gives
moved.ids;          // the ids in the new space, in the order given
moved.clearedLinks; // links to objects left behind, cleared in the new space
moved.conflicts;    // fields that held a conflict, resolved by the move

const later = await personal.moves.laterEdits();   // [{ id, space, edits }]
await personal.moves.carryOver(later[0].edits);
const twice = await personal.moves.conflicts();     // objects two moves sent to two spaces at once
```

[RFC 0016](0016-moving-an-object.md) designs the move; this section names its calls.

- **`space.move(objects, destination)`** moves objects of this space to the space `destination`, keeping their ids ([RFC 0016, "What a move is"](0016-moving-an-object.md#what-a-move-is)), apart from an edge whose ends the move writes with the new space, which takes the id they derive there; `ids` gives each object's id in the new space ([RFC 0018, "An end that moves"](0018-model-api-for-placement.md#an-end-that-moves)). It takes the objects the SDK read, as `createAdHoc` does, writes the new space first, then the old, and resolves once both are folded on this device. It gives `{ notice, ids, clearedLinks, conflicts }`. A refused change on either side shows in `space.status` and in `db.sync`, as for any write.
- **Its stored files.** Before it writes the move, the SDK asks the relay to copy each stored file the objects hold into the destination's file store under the same id, so the reference stays valid there; the app neither downloads nor uploads the file, and the moving member need not hold it locally. An inline file and a reference travel in the log, as every field does ([RFC 0016, "Its files"](0016-moving-an-object.md#its-files)). A move back into a space that already holds the object refuses a written file field with `notAllowed`, as it refuses a written rich-text field, until a move back writes only the difference (NOC-581).
- **It refuses**, with nothing written: an object of another space or one that is already moved (`invalidValue`); a mover that may not write in either space (`notAllowed`, `notMember`); a destination of another model (`spaceOfAnotherModel`); an object that holds a personal value (`notAllowed`), until personal fields in a move are built, and then `noPerson` and `personKeyNotHeld`; and an object whose plugin field holds a value (`notAllowed`, with the text `error.movePluginLater`), until its plugin defines how its field moves, through an API that [RFC 0011](0011-plugin-field-types.md) gains later (2026-11-29, NOC-489; NOC-692); an object whose plugin fields are unset moves.
- **The notice `objectMoved`** says what the move does not do: the members of the old space keep the history and the state at the move, and the members of the new space read the objects from the move on ([RFC 0016, "The SDK call and its notice"](0016-moving-an-object.md#the-sdk-call-and-its-notice); [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)).
- **The trace.** A read of a moved object in the old space gives `{ $id, $moved: { space } }` and no fields, and the object leaves the old space's queries. A write to it is refused with `moved`, which names the new space. A link to it, and a reference to it from the same space, read `"moved"` ([Conflicts, lost removals and link states](#conflicts-lost-removals-and-link-states)), and a reference to it from another space follows the trace ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves)). In the new space, a reference among the moved objects names the new space, and one to an object left behind keeps naming the old space ([RFC 0016, "Links in the moved object"](0016-moving-an-object.md#links-in-the-moved-object)).
- **`space.moves`** reads what happened to the space's moved objects after their move, from the old space's log, each time the app asks ([RFC 0016, "Later edits"](0016-moving-an-object.md#later-edits)). `laterEdits()` lists, per moved object and the space it moved to, the edits that reached the old space from members that had not seen the move: each a set, an add, a remove, a delete or a restore, or one the SDK cannot write again, such as a personal value, a plugin's operation or a create. `carryOver(edits)` writes chosen later edits into the new space as one `write`, each as the old space holds it; it refuses, writing nothing, an edit that is not a later edit of this space and edits of objects moved to different spaces (`invalidValue`), and an edit it cannot write again (`notAllowed`). `conflicts()` lists the objects two moves sent to two spaces at once, with the space the winning move names and the spaces the lost moves name ([RFC 0016, "Two moves at once"](0016-moving-an-object.md#two-moves-at-once)).

The options not taken are RFC 0016's: a new id in the new space, later edits that the SDK carries over by itself, and a link to a moved object that reads `"deleted"`. A `space.moves` that keeps later edits stored on the trace was not taken either: the log already holds them, so the SDK computes them when asked, and a database reopened from disk lists the same ones.

### Accounts and devices

[RFC 0010](0010-accounts.md) designs accounts: the account key, the recovery code, pairing a device or an agent, and linking the accounts that each database draws today. The rest of the API refers to pairing, because an agent needs a certificate from its account before it can join a space. Its calls:

```ts
// On the new device or agent, a database opened for pairing shows its invitation:
const db = await nc.open({ model, lock, pairing: "request" });
const invitation = await db.invitation();
// The new device shows invitation.fingerprint next to it.

// On a device of the account, the digits for the person to compare, then,
// after the person confirmed:
const digits = await db.account.pairingFingerprint(invitation);
const { answer } = await db.account.pair({ kind: "device", invitation });

// Back on the new device:
await db.account.completePairing(answer);

// On a new device, recovering the account from its code:
const recovered = await nc.open({ model, lock, recover: words });
```

- **`nc.open({ model, lock, pairing: "request" })`** opens a database for pairing; its invitation carries no certificate yet ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)).
- **`db.account.pairingFingerprint(invitation)`**, on a device of the account, returns the invitation's fingerprint as twelve blocks of five digits, which a person compares with the `fingerprint` the new device shows under its own invitation before the app pairs it ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account), step 2). For a member waiting to be paired it is the member's own fingerprint, for a certified invitation its account's: the core's `Invitation::fingerprint()`, so both SDKs show the same digits. A text the core does not read as an invitation fails with `invalidValue`. `nc.invitation(text)` stays synchronous and leaves `fingerprint` unset, since only the core computes it (2026-11-13, NOC-305); asking the open database costs the app one `await` (2026-11-27, NOC-583). Two options were not taken: computing the digits in TypeScript, which would make an SHA-256 library the SDK's first runtime dependency, and pairing by scanned code only, which leaves out a device without a camera.
- **`db.account.pair({ kind, invitation })`**, on a device of the account, returns `{ answer, added, askAdmins }`: the answer, which carries the certificate and for a device the sealed account key, and the spaces the SDK added the new device to and those whose admins the app asks, as Rust's `Paired` below. `kind` is `"device"` or `"agent"`. Pairing the same invitation again, after its answer was lost or an earlier pairing stopped partway, counts each space where the member already is a member under this account's certificate as done, adds it to the spaces it is still missing from, and returns a fresh answer; a member another account certified is still refused with `alreadyMember` ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)).
- **`db.account.completePairing(answer)`**, on the new device, takes the answer. Linking a database that already has data uses the same calls, so there is no `db.account.link`.
- **`nc.open({ model, lock, recover })`** recovers an account from its recovery code onto a new database, or onto one opened with `pairing: "request"` that waits to be paired, as when the person has no device of the account at hand. On a waiting database, the SDK drops the member key it drew for the pairing and recovers the account onto that database, and `db.account.origin` reads `"recovered"`; a pairing answer that arrives later for the dropped member key fails with `invalidCertificate`. A database that holds an account, and a waiting database that already holds spaces, refuse the code with `invalidValue` and stay as they were ([Errors](#errors); [RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)).
- **The recovery code** is handed to the app when the account is created, and on every open until the person confirmed it, as an object whose string, JSON and debug forms are redacted. The app shows the words, and once the person stored them, asks for the two words at the positions `challenge()` gives and passes them to `confirm(answers)` ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code); 2026-11-23, NOC-502). In TypeScript, `db.account.recoveryCode()` returns `Promise<RecoveryCode | null>`, as Rust's `recovery_code()` does: the code until the person confirmed it, then `null`. `RecoveryCode` is an exported type, `{ words(): readonly string[]; challenge(): readonly [number, number]; confirm(answers: readonly [string, string]): Promise<void> }`, with the twelve words. `db.account.recovered()` returns `Promise<Notice | null>`: `accountRecovered` on the open that recovered the account, else `null` (2026-11-15, NOC-321).
- **`db.account.origin`** is `"created"`, `"paired"` or `"recovered"`, read-only: whether this database drew its account, completed a pairing into it, linking included, or recovered it, so that an app seeds its first data only where the account was created and a paired device waits for sync. It is `null` while the database waits to be paired. In Rust it is `Account::origin()`, which returns `Option<AccountOrigin>`; since `Origin` already names whose change a fold folded ([Subscribe](#subscribe)). The database keeps it beside its log, and one from before works it out once ([RFC 0010, "The account space"](0010-accounts.md#the-account-space); 2026-11-29, NOC-586, NOC-682, NOC-683). Two options were not taken: `db.account.joined`, a boolean that does not tell a recovered device apart, and no field, with the guides describing an inference from the recovery code.
- **`db.account.removeMember(memberId, { recover })`** removes a lost device or an agent from every space the account administers, as one action on the account, with the recovery code, which the new account key needs ([RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device)).

**Proving the account to an app.** An app that must show its own backend, or anyone else, that it acts for an account has the account key sign bytes it chooses, under a context it names; whoever knows the account's identity verifies the signature without a database ([RFC 0003, "Account signature"](0003-keys-and-cryptography.md#account-signature)):

```ts
// On a device of the account:
const signature = await db.account.sign("nexflow.it/agent-login", challenge); // a Uint8Array
// Anywhere, with no database, given the identity db.account.identity gave:
// The number of the account key statement that signed, or null:
const number = await nc.verifyAccountSignature(identity, "nexflow.it/agent-login", challenge, signature);
```

```rust
let signature: Vec<u8> = db.account().sign("nexflow.it/agent-login", &challenge)?;
let number: Option<u64> = nocentraldb::verify_account_signature(&identity, "nexflow.it/agent-login", &challenge, &signature);
```

- **`db.account.sign(context, bytes)`** returns `Promise<Uint8Array>`, the bytes of RFC 0003's account signature over `bytes`, a `Uint8Array`, under `context`. In Rust, `Account::sign(&self, context: &str, bytes: &[u8]) -> Result<Vec<u8>, Error>`, synchronous, as `Account::identity()` is. `context` is 1 to 64 printable ASCII characters other than the space, such as `"nexflow.it/agent-login"`, and `bytes` at most 65,536 bytes; either outside its limit fails with `invalidValue`, whose message names the limit and never the bytes. Only a device of the account holds the account key, so a database that holds none, an agent's paired into an account, a sub-agent's or one waiting to be paired, fails with `notAllowed`.
- **`nc.verifyAccountSignature(identity, context, bytes, signature)`** returns `Promise<number | null>`: when `signature` is an account signature of the account whose identity is `identity`, the 64 lowercase hex digits of `db.account.identity`, over `bytes` under `context`, the number of the account key statement that signed it, 1 for the account's first account key and higher for each later one; otherwise `null`. In Rust, `nocentraldb::verify_account_signature(identity: &str, context: &str, bytes: &[u8], signature: &[u8]) -> Option<u64>`, a function of the crate that needs no `Db`. It never throws: an identity, a context or bytes outside their form, or a signature that does not read, give `null`, in Rust `None`. TypeScript verifies with the platform's Web Crypto, Ed25519 and SHA-256, which is why it returns a promise; Rust verifies with the core's Ed25519. RFC 0003's test vectors pin that both answer the same. Not taken: verifying through the core in a worker, which starts the WebAssembly module for each call; an Ed25519 library as the SDK's first runtime dependency; the signature as a text with a prefix, where the app sends it as it sends any other bytes; a boolean, which leaves an app no way to refuse an earlier account key; and the lowest number the app accepts as an argument, which every caller must know before its first check (NOC-868).
- **What it proves.** That a device of the account signed these bytes under this context: never that a person approved them, nor when. A signature made by an account key that was later replaced still verifies, since the verifier keeps no state; it answers that key's lower number, so an app's backend that keeps the highest number it has seen for an identity refuses it ([RFC 0003, "Account signature"](0003-keys-and-cryptography.md#account-signature)). An app that must refuse a replay signs a fresh challenge of its backend.

**The Rust forms and what the calls return** (2026-11-12, NOC-273):

```rust
// On the new device or agent:
let db = Db::open(OpenOptions::new(lock).path("./data").pairing()).await?;
let invitation = db.invitation().await;

// On a device of the account:
let paired = db.account().pair(PairKind::Device, &invitation).await?;
// paired.answer: the PairingAnswer to show; paired.added: one (space, notice) per space the
// new device was added to; paired.ask_admins: the spaces whose admins the app asks.

// Back on the new device:
let notices = db.account().complete_pairing(&answer).await?;

// On a new device, recovering the account:
let db = Db::open(OpenOptions::new(lock).path("./data").recover(&words)).await?;

// Showing the recovery code until the person stored it:
if let Some(code) = db.account().recovery_code().await? {
    show(code.words());                          // twelve words; Display and Debug print "RecoveryCode(redacted)"
    let [first, second] = code.challenge();      // two positions, counted from 1, picked at random
    code.confirm([&ask(first), &ask(second)]).await?;
}
```

- **`OpenOptions::pairing()` and `OpenOptions::recover(words)`** are the Rust forms of `pairing: "request"` and `recover`, builder methods as `agent()` is. `recover` takes the words as the person typed them, separated by white space and in any letter case; `Db::open` fails with `invalidValue` when they are not twelve words of the list or their checksum fails, and creates nothing. Not taken: a `Mode` enum passed to one method, which adds a type for two choices, and separate constructors such as `Db::recover`, which would duplicate every other option.
- **`db.account()`** returns an `Account`, a handle as `db.spaces()` and `db.sync()` are, with `pair`, `complete_pairing`, `remove_member` and `recovery_code`. In TypeScript the same calls stay on `db.account`.
- **`Account::pair(kind, &invitation)`** takes a `PairKind`, `PairKind::{Device, Agent}`, and returns a `Paired { answer: PairingAnswer, added: Vec<(SpaceId, Notice)>, ask_admins: Vec<SpaceId> }`: the answer to show, one notice per space the SDK added the new device to, and the spaces where no device of the account is an admin, whose admins the app asks ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)). For an agent, `added` and `ask_admins` are empty. In TypeScript `db.account.pair` returns the same three fields, `{ answer, added, askAdmins }`, rather than the answer alone, since the notices must reach the app. `added` is `[{ space, notice }]`, objects as the rest of the TypeScript API returns them (2026-11-15, NOC-321). `PairKind` was taken over the existing `MemberKind`, which also holds `SubAgent`, a kind nobody pairs.
- **`PairingAnswer`** is public data with a text form, as `Invitation` is: `Display` gives it, `FromStr` reads it and fails with `invalidValue` ([RFC 0010, "The pairing answer"](0010-accounts.md#the-pairing-answer)). For a device, it carries the account key sealed to one device, which only that device opens, so it is not redacted. In TypeScript `PairingAnswer` is an exported type with `toString()`, and `nc.pairingAnswer(text)` reads one back: it checks only the prefix and the encoding and fails with `invalidValue` otherwise, as `nc.invitation` does (NOC-305), and `completePairing` checks the rest (2026-11-15, NOC-321).
- **`Account::complete_pairing(&answer)`** returns the notices of the pairing on this device: `DevicePaired` or `AgentPaired`, and `AccountLinked` when the database had an account of its own. In TypeScript `db.account.completePairing(answer)` returns `{ notices }`, as the other calls return `{ notice }` (2026-11-15, NOC-321).
- **`Account::remove_member(member, &words)`** takes the recovery code, which RFC 0010's third step needs for the new account key, and returns a `Removed { removed: Vec<(SpaceId, Notice)>, ask_admins: Vec<SpaceId>, notice: Notice }`: the spaces it removed the member from, each with `MemberRemoved`'s notice, the spaces whose admins the app asks, and `AccountKeyRenewed`. In TypeScript, `db.account.removeMember(memberId, { recover: words })` returns `{ removed: [{ space, notice }], askAdmins, notice }`, its spaces objects as `pair`'s `added` are (2026-11-15, NOC-321). Not taken: removing without the code and renewing the account key in a second call, which would let an app stop after the first and leave the lost device's account key valid.
- **`RecoveryCode`** holds the code until the person confirmed it. `Display` and `Debug` print `RecoveryCode(redacted)`, it implements no serde trait, so no serializer can put it into a log, and `words()` gives the twelve words as `[&'static str; 12]`, the one way to read them. `challenge()` gives `[usize; 2]`, two different positions from 1 to 12 in order, which the SDK picked when it handed out this object, so they stay the same for it and the next `recovery_code()` picks new ones. `confirm(&self, answers: [&str; 2])` takes the words the person typed back at those positions, in that order: when both match, ignoring letter case and the spacing around a word, the SDK forgets the code and keeps only the recovery key's public half ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)); a word that does not match fails with `invalidValue`, naming its position, never a word, and the code stays. `confirm` borrows the code rather than consuming it, so the same object takes a corrected answer (2026-11-23, NOC-502). Not taken: positions the app chooses, which would let an app ask for the same two words every time; and answers that carry their own positions, which the app would have to copy from `challenge()` without adding anything. In TypeScript, `code.words()` is a method and `toString()`, `toJSON()` and Node's inspect give `"RecoveryCode(redacted)"`. A serde form that writes the redacted text was not taken: it would let a code pass through a serializer silently.
- **When the app gets it.** The first open of a database that is opened neither for pairing nor for recovery, nor as a sub-agent, creates the account and its code. The SDK keeps the code in the keystore or key file, next to the account key, until `confirm(answers)` succeeds. `db.account().recovery_code()` returns `Some(code)` on every open until then and `None` after, so an app that crashed before it showed the code shows it on the next open. Not taken: handing the code only as a return value of the open that created the account, which a crash loses for good; and a notice stream for it, which an app that does not follow it misses.

**The notices of accounts** (2026-11-12, NOC-273), as `NoticeCode` values with their texts, copied from `texts/notice/`, their source:

| Code | Returned by | Text |
| --- | --- | --- |
| `DeviceAdded` | `pair`, once per space the new device joins | "Your new device was added to this space and reads its whole history." |
| `DevicePaired` | `complete_pairing` of a device | "This device now holds your account key. Keep your recovery code: it is the way back if you lose every device." |
| `AgentPaired` | `complete_pairing` of an agent | "This agent acts for your account in the spaces an admin adds it to. It holds no account key." |
| `AccountLinked` | `complete_pairing` of a database that had its own account | "Spaces this database joined before keep its old account. Other members see it as linked to yours." |
| `AccountRecovered` | `db.account().recovered()`, on the open that recovered the account (2026-11-13, NOC-289) | "Your account is back with a new account key. Your spaces come back when one of their members adds this device." |
| `AccountKeyRenewed` | `remove_member` | "Your account has a new account key. Members that have not learnt it yet still accept the old one." |

Reusing `MemberAdded` for the automatic adds was not taken: its text speaks of a member someone chose to add, not of the person's own device.

**Admission on a relay with open signup** ([RFC 0015, "In the SDK"](0015-relay-admission.md#in-the-sdk); 2026-11-23, NOC-493):

```ts
const db = await nc.open({
  model, lock, relay,
  admission: (identity) => fetch("/api/ncdb-admission", { method: "POST", body: identity }).then((r) => r.text()),
});
db.account.identity; // the recovery key in hexadecimal, or null while waiting to be paired
```

```rust
let db = Db::open(OpenOptions::new(lock).path("./data").relay(url).admission(|identity| async move {
    backend.admission(&identity).await // Result<String, E>: the text ncdb-admit-1:...
})).await?;
let identity: Option<String> = db.account().identity();
```

- **`db.account.identity`** is the account's identity, its recovery key in lowercase hexadecimal: public, the same on every device and agent of the account, and kept by a recovery and by removing a lost device ([RFC 0015, "The account's identity"](0015-relay-admission.md#the-accounts-identity)). It is `null` while the database waits to be paired, and `completePairing` sets it. In Rust, `Account::identity()` returns `Option<String>`.
- **`admission`**, an option of `nc.open`, and `OpenOptions::admission(f)` in Rust, take the app's function that fetches an admission from its backend for that identity and answers its text, `ncdb-admit-1:...`. When the relay refuses a new space with `not_allowed`, the SDK calls it, presents the answer with `admit` ([RFC 0007, "Admit: present an admission token"](0007-relay.md#admit-present-an-admission-token)) and pushes the space again, once; the next refusal calls it again, so an admission that lapsed is renewed the same way. A function that throws, in Rust one that returns an error, or a text that is no admission, leaves the space refused as without the function, and the SDK logs neither. The developer handles a string from its own backend, never a key (principle 5).

A database that is neither paired nor recovered, nor a sub-agent's, creates an account of its own on its first open, keeps the account key next to the member key, and certifies its own member with it: as a device, or as an agent when the Rust SDK opens it with `agent()` ([The Rust SDK](#the-rust-sdk); [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)). A person's devices are unrelated accounts until they pair or link ([RFC 0010](0010-accounts.md)), so `members.add` asks for the fingerprint of each, as for any account new to the device. Two options were not taken: the app passing the account key, which puts a key in the app's hands and which principle 5 rules out; and no space until accounts exist, which blocks every space.

## Files

```ts
const original = await space.files.add(bytes, { name: "whiteboard.jpg", type: "image/jpeg" });
const preview = { bytes: await makePreview(bytes), name: "whiteboard.webp", type: "image/webp" };
const { ids } = await space.write((tx) => {
  tx.create(model.images, { note, preview, original });
});

const row = space.get(model.images, ids[0]);    // { preview: { bytes, ... }, original: { id, name, type, size } }
const file = space.files.open(row.original);     // { state: "here" | "remote" | "fetching" | ... }
if (file.state === "remote") await space.files.keep(row.original);
```

[RFC 0022](0022-files-and-images.md) designs files; this section names the calls for a stored file. An inline file needs no call: a `write` sets its bytes, and a read gives them ([Field operations per field type](#field-operations-per-field-type); [Get by id](#get-by-id)).

- **`space.files.add(bytes, { name, type })`** seals a stored file into the member's file store and returns a file to set in a `write`; the file is local on the writing device. A file above the cache limit in a browser is the one exception: it is uploaded within `add` and kept nowhere on the device (see below). In TypeScript it takes a `Uint8Array`, or a `Blob` such as the `File` a person picked, which it reads part by part, so the page never holds the whole file. A stored file above 1 GiB is refused with `fileTooLarge`, naming the limit, before anything is written. A stored file that no `write` sets is never uploaded and is deleted when the database closes. Otherwise `add` needs no relay, as no `write` does, and can run for many files at once; one `write` may set any number of them ([RFC 0022, "On a member"](0022-files-and-images.md#on-a-member)).
- **Upload before push.** The SDK uploads a stored file before it pushes the first change that names it, so a member that receives the change can load the file at once. It uploads the files of a push in parallel, a few parts at a time, and resumes an upload broken off. When the relay refuses an upload, with `file_quota` for example, the SDK pushes the change anyway, keeps the sealed file, reports the refusal in `space.status`, `fileQuota` for the quota, and uploads the file again once the relay accepts it; other members read the file as `waiting` until then ([RFC 0022, "On a member"](0022-files-and-images.md#on-a-member)).
- **`space.files.open(file)`** answers at once, from the member's copy, with the file's state, and never waits for the network; **`space.files.subscribe(file)`** follows one file's state as it changes.
- **`space.files.keep(file)`** loads the file if it is not local and keeps it, and resolves once it is local. **`space.files.release(file)`** deletes this member's local copy; the reference, any inline preview and every other field stay, and `keep` loads the file again later. By default a member holds a stored file only when it wrote it or its app asked for it, and the SDK never releases a file on its own. **`nc.open({ files: "all" })`** keeps every stored file of the database's spaces, for a device that should hold a full copy, such as an agent on a server.
- **The app's cache.** Its policy, its limit and what it evicts are the app's. **`space.files.info(file)`** gives the file's size, whether it is local, and when this device last opened it; **`db.files.localSize()`** gives the bytes of every stored file local on this device; **`db.files.subscribe(listener)`** reports each load that finishes or fails, with the space, the file and its new state. When a file was last opened never leaves the device ([RFC 0022, "On a member"](0022-files-and-images.md#on-a-member)).
- **`space.files.save(file, sink)`** decrypts a stored file into a sink: in TypeScript a `WritableStream` the app gets from a save dialog or a service worker, in Rust a writer. The SDK opens no dialog. It works for any file, kept or not: a file that is not local is downloaded, checked chunk by chunk and written to the sink as it arrives, and never kept in the member's store. Offline, a file that is not local is refused with `unavailable`.
- **The cache limit in a browser.** A browser keeps no stored file above `nc.open({ fileCacheLimit })`, in bytes: 104,857,600, 100 MiB, unless the app sets another. The option applies in a browser only; natively, and in a Tauri app, a member keeps any file as above. In a browser:
  - **`add` of a file above the limit** seals it from the `Blob` the app passes, chunk by chunk, and uploads each part as it goes, without writing a sealed copy into the browser's storage, so the browser's quota does not limit it. It finishes the upload and its commit before it returns the file, which then reads `remote` on this device. A broken connection resumes within the call. Offline, it is refused with `unavailable`; a commit the relay refuses for the quota throws `fileQuota`, since no sealed copy is left to upload later, and nothing is returned to write. A reload or a closed tab ends the upload; the next `add` starts again from the beginning, and the relay drops the parts already uploaded when the unfinished upload expires ([RFC 0022, "At the relay"](0022-files-and-images.md#at-the-relay)).
  - **`keep` of a file above the limit** is refused with `notCacheable`; `files: "all"` skips such files and refuses nothing. The app opens such a file online with `save`, as a normal download, and shows offline that it needs a connection.
- Deleting stored files is deferred (RFC 0022, step 6).

**The states** of a stored file, as `open` gives them ([RFC 0022, "What a member sees before the bytes arrive"](0022-files-and-images.md#what-a-member-sees-before-the-bytes-arrive)):

| State | Meaning |
| --- | --- |
| `here` | The file is local. `bytes()`, `blob()` and `stream()` open it. |
| `remote` | The relay holds it and this member does not. `keep` loads it, except a file above the cache limit in a browser, which `keep` refuses with `notCacheable`. |
| `fetching` | The member is loading it, with the bytes so far. |
| `waiting` | The relay does not hold it yet: its writer has not uploaded it, is offline, or was refused. |
| `erased` | Its reference is a personal value whose person was erased. |
| `damaged` | The bytes do not match the id, a chunk fails to open, or the relay answers `file_mismatch`. It names the member whose change carried the reference. |

`erased` and the reference are shared state, the same on every member that holds the same changes; `here`, `remote`, `fetching`, `waiting` and `damaged` are local information, which a member shows and never folds into the state.

## Sync and status

```ts
const sync = db.sync.current();
// { connection: "connected", relay: "wss://relay.example.com", unconfirmed: 3, refused: 0, epochChanged: false }

const status = project.status.current();
// { role, initialSyncComplete, behind, gaps, parked, rejected, refused, lostGrants,
//   equivocations, exposed, waitingForKey, provisionalErasures, onlyMember }

const stop = db.sync.subscribe((sync) => showConnection(sync));
await db.sync.pause();
await db.sync.resume();
```

**The relay connection.** `nc.open({ relay })` names one relay for the database. Moving a space between relays is not designed ([RFC 0007, "What this RFC does not cover"](0007-relay.md#what-this-rfc-does-not-cover)); a relay per space can be added as an option of `db.spaces.create` later, and was not taken for now. The SDK opens one connection, authenticates with the member key, pulls, pushes and subscribes for every space, and reconnects with backoff when the connection drops ([RFC 0007, "Island mode"](0007-relay.md#island-mode)). `relay` also takes a function that returns the URL, `() => Promise<string>`, in Rust `OpenOptions::relay_with(f)` beside `relay(url)`: the SDK calls it before each connect, so a short-lived token in the URL, which the relay's authorizer checks on `$connect`, is renewed when the SDK reconnects (2026-11-23, NOC-496). The app never sees the protocol. `db.sync.pause()` and `resume()` stop and restart it, for an app that wants to stay offline.

**`db.sync`**, a report:

| Value | Meaning |
| --- | --- |
| `connection` | `"connected"`, `"connecting"`, `"offline"` (no relay reachable, the SDK retries), `"paused"` or `"none"` (opened without a relay). |
| `relay` | The relay `nc.open` named, or the one its relay function last gave, without user, password, query string and fragment, which may carry a credential (NOC-495); absent without one. A token belongs in the query string, never in the path. In a browser tab that reaches another tab's database, it is the owning tab's relay, which serves every tab ([RFC 0006, "The browser"](0006-local-view.md#the-browser)). TypeScript only (2026-11-13, #317). |
| `unconfirmed` | This member's changes the relay has not confirmed, as `db.durability` counts them ([RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)). |
| `refused` | Changes of this member the relay refused ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). |
| `epochChanged` | The relay was restored and the SDK is pushing again what it lost ([RFC 0007, "Restores and the relay epoch"](0007-relay.md#restores-and-the-relay-epoch)). |
| `error` | The last error of syncing; never content. Either an error that stops syncing, such as `unsupported_version`, by its RFC 0007 code, where a code RFC 0007 does not list shows as `unknown_error`, so the app still learns that syncing stopped, and the relay's own text never reaches the app; or `compacted`, once the relay answered a `pull` or `subscribe` of a space with it ([RFC 0007, "The errors"](0007-relay.md#the-errors)): the SDK cannot fetch the archive yet, so it stops syncing only that space, keeps its cursor, folds nothing of the compacted range and does not ask the relay for the space again until the database is opened again, while every other space keeps syncing; local writes to the space stay unconfirmed, and the code stays until the database is opened again, as `not_member` stays (Carsten, 2026-11-28, NOC-639; NOC-630); or `upload_failed` while the upload URL of a large change refuses its upload with an HTTP status ([RFC 0007, "Large changes"](0007-relay.md#large-changes)): the connection stays up, the change stays unconfirmed and goes up again after a backoff, and an upload that goes through clears the code (2026-11-16, NOC-349); or `relay_url_failed` while the app's relay function throws, gives no `ws://` or `wss://` URL, or gives none within 30 s, where a late answer of that call is ignored (Carsten, 2026-11-27, NOC-572), or `connect_refused` while the relay's endpoint refuses the connection with HTTP 401 or 403, as an authorizer refuses a token that expired. Both keep the SDK retrying with backoff, and a connection that goes through clears them. A browser does not tell the SDK why a WebSocket failed, so there a refused connection shows as `"offline"` without `connect_refused` (NOC-496). |

In Rust the report is a `SyncReport`, and its values are a `SyncStatus`; a space's report, below, is a `SpaceStatusReport`, and its values are a `SpaceStatus` ([The Rust SDK](#the-rust-sdk)).

An unknown relay code is shown as `unknown_error` because a faulty or hostile relay could otherwise put any string where the app reads `error`. An empty `error` would not tell the app why syncing stopped, and keeping the previous `error` could show a stale reason; neither was taken.

**`space.status`**, a report per space, with everything a space can hold that an app does not see in a read:

| Value | Meaning |
| --- | --- |
| `role` | This member's role, or `"removed"`. A removed member keeps reading its copy until it discards it ([Discarding a space's copy](#discarding-a-spaces-copy)). |
| `initialSyncComplete`, `behind` | Whether the first pull reached the head, and how many relay positions the member has heard of but not folded ([RFC 0006, "Reads never touch the network"](0006-local-view.md#reads-never-touch-the-network)). |
| `gaps` | Dependencies the member does not hold ([RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies)). |
| `parked` | Per reason, the parked changes and operations, and the highest model version they need; "another model" apart ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model)). |
| `rejected` | Per reason, the rejected changes ([RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes)). |
| `refused` | This member's changes in this space the relay refused, by change id and code. They stay folded on this member and do not reach members that sync only through the relay; the app may write a change that reverts one ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). |
| `lostGrants`, `equivocations` | RFC 0008's lost grants, and members that wrote two changes under one sequence ([RFC 0008, "The cutoff"](0008-membership.md#the-cutoff)). |
| `exposed`, `waitingForKey` | Whether members write under a generation a removed member may hold, and whether this member waits for an envelope ([RFC 0008, "Two removals that rotate the key at once"](0008-membership.md#two-removals-that-rotate-the-key-at-once)). |
| `provisionalErasures` | The erasures of this space that are still provisional, each with its shred, its age on this device, whether this device's account may take it back (`canUndo`), the member that performed it (`performer`), and the notice `erasurePending`. A space whose members all belong to one account signs off its own erasures, which stay provisional for 7 days ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)). Every device of the account sees it, and an app must show it: it is how the account's owner notices, on another device, an erasure by a stolen one while it can still be taken back (2026-11-11, NOC-230). |
| `onlyMember` | Whether this member is the space's only member. Recovery restores the account, not its spaces, and a space comes back only when another member adds the new device, so losing this device, or this agent's storage, loses the space for good ([RFC 0010, "What it restores"](0010-accounts.md#the-recovery-code)). It turns false when a second member is added and true again when that member leaves or is removed; a removed member reads false. An app that must not lose a space adds a second member: another person, an agent, or a second device of the account, which pairing adds to every space a device of the account administers (NOC-494). |

**Durability** is RFC 0006's `db.durability`: `current()`, `subscribe(listener)` and `requestPersistent()`, with `storage`, `unconfirmed`, `oldestUnconfirmedAt` and `atRisk`, and in TypeScript `waitingForTab`, true while this browser tab has waited 1 s or longer for the storage another tab of the app still holds (2026-11-16, NOC-355), and `droppedEdits`, the rich-text edits from the outbox in the page that this tab could not write and deleted, each `{ space, collection, id, field, reason, code }` with no content ([RFC 0013, "When the page goes away: the outbox"](0013-rich-text.md#when-the-page-goes-away-the-outbox); NOC-655) ([RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)). It is on every target; natively `storage` is `"persistent"`.

**`db.view`**, a report of the view itself: whether a rebuild runs and how far it is ([RFC 0006, "What a rebuild costs"](0006-local-view.md#what-a-rebuild-costs)). In TypeScript its value is `{ rebuild: { folded, total } | null }`, Rust's `ViewStatus` in camelCase, with `rebuild` null while no rebuild runs (2026-11-14, NOC-317).

**Confirmation of one write.** `write` resolves on the device. An app that must know when the relay holds a change reads `db.sync.isConfirmed(result.change)` or waits for it with `db.sync.confirmed(result.change)`, a promise that resolves when the relay records a position for it. It may never resolve: the relay can refuse the change, or never be reached.

## Errors

The SDK throws one error class, `nc.Error`, with a string `code`, the ids it concerns in `ids`, each as text, and, for `unknownAccount`, the account's fingerprint in `fingerprint`, a plain string of the twelve blocks (2026-11-12, NOC-274). Codes are easy to match on in both SDKs, map one to one to Rust's `ErrorCode`, and keep the API surface small; a class per error was not taken. An error never carries content, a key or a personal field: "Decryption failed for change C in space S, generation 4" is the model ([RFC 0003, "Keys never reach logs, errors or telemetry"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry)).

| Code | Thrown by | When |
| --- | --- | --- |
| `lockOutOfDate` | `nc.open` | The model names a collection, field or index the lock does not have, or with another type. Run `ncdb model build`. |
| `modelRefused` | `nc.open` | The lock cannot be read or breaks RFC 0005's rules, has another `model.id` than the stored one, or is neither an additive successor of the newest lock nor an older lock the newest one descends from; lists each refused change ([RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device)). In a browser tab, also when its lock differs from the file's ([RFC 0012, "What changes for developers"](0012-multi-tab-browser-storage.md#what-changes-for-developers)). |
| `spaceOfAnotherModel` | `db.spaces.get`, writes | The space's genesis names another `model.id`; names both ids. |
| `storageFull` | writes, `nc.open` | The disk or the browser's quota is full. |
| `storageFailed` | writes, reads, `nc.open`, `Db::open` | Any other storage failure, such as a damaged database file, or an existing database whose key file or keystore entry is gone or does not read as a key record ([The Rust SDK](#the-rust-sdk)). Freeing space would not help, so it is not `storageFull`, at the cost of one more code. In a browser tab, also a write that the owning tab took and never answered because its tab ended without giving the database up, as when it crashed: the message says the write may or may not have run, and the SDK does not send it again, which could apply it twice; the app reads and decides (NOC-177; [RFC 0006, "The browser"](0006-local-view.md#the-browser)). A new error code for that case, such as `ownerClosed`, was not taken. |
| `keyStoreUnavailable` | `nc.open` in Node.js, `Db::open` | No platform keystore is reachable and the app named no key file. The message names the key-file option, `keyFile` or `key_file` ([Open and close](#open-and-close)). |
| `storageUnavailable` | `nc.open` in a browser, without `inMemory` | The browser window has no OPFS, as a private window of Firefox or Safari: the database would live only in one tab's memory, so it does not open, and the app tells its user to use a normal window (2026-11-16, NOC-347; [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)). |
| `storageLost` | `nc.open` in a browser | This browser had the database open before, and the browser has since dropped its files on OPFS while IndexedDB kept the SDK's record of it, as Chromium does with a private window's OPFS after ten minutes with no database open. Nothing is opened; the app opens with `ifStorageLost: "open-empty"` to start an empty copy (NOC-445; [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports)). TypeScript only: the Rust SDK opens no browser database. |
| `closed` | every call | The database was closed. |
| `notFound` | `space.update`, `delete`, `restore`, `db.spaces.get`, writes, queries, `members.remove`, `members.setRole` | The copy holds no such object or space, or a space it is still joining ([Spaces](#spaces)), or a call names a collection, field or index the lock does not have. TypeScript catches the latter when it compiles; Rust, which names them by text, cannot. A membership call is `notFound` when its member id is not a current member of the space, because it never was or was removed already; the SDK writes no removal the fold would take as a no-op (NOC-169). |
| `personKeyNotHeld` | writes | A personal field's person has a person key this device does not hold yet; the app retries once sync has fetched it (2026-11-12, NOC-255; [Personal fields](#personal-fields)). |
| `invalidValue`, `deprecated`, `noPerson` | writes, queries; `invalidValue` also `nc.open`, `Db::open`, `members.remove`, `space.compare`, `space.discard`, `db.account.sign`, `space.author` and `space.history` | See [Field operations per field type](#field-operations-per-field-type) and [Personal fields](#personal-fields). A query is `invalidValue` when it fixes another number of equality values than its index declares, asks for a page size of 0 or above the maximum, or uses an index of the other scope: `space.find` on an index without `scope: "space"`, or `db.find` on one with it. Opening is `invalidValue` when it names neither a path nor memory to keep the database in ([Open and close](#open-and-close)), or when it brings a recovery code to a database that holds an account, or to one waiting to be paired that already holds spaces: a recovery code recovers an account onto a new database or onto one waiting to be paired, and the refused database stays untouched ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)). `space.compare` is `invalidValue` for a version of another space or a text that is no version ([The causal version of objects](#the-causal-version-of-objects)). `space.author` is `invalidValue` for a text that is no change id, and `space.history` for a page size above 1000 or a cursor of another object's history or of the other order ([Who wrote a change, and an object's history](#who-wrote-a-change-and-an-objects-history)). `members.remove` of the member itself is `invalidValue`: a member that leaves must not know the next key, while `remove` always rotates, so leaving is `space.leave()` (NOC-169). `db.account.sign` is `invalidValue` for a context or bytes outside their limits ([Accounts and devices](#accounts-and-devices)). `space.discard` is `invalidValue` while the space holds changes of this member that no relay confirmed, unless the app passes `discardUnconfirmed`, and while a relay has not confirmed this member's leave ([Discarding a space's copy](#discarding-a-spaces-copy)). |
| `tooLarge` | writes | One operation of the write, or the operations of one object together, do not fit into one change under the relay's change limit of 16 MiB; names the object, the size and the limit. A larger write of many objects is split instead ([One write, one change](#one-write-one-change); 2026-11-23, NOC-431). |
| `fileQuota` | `space.files.add` of a file above the cache limit in a browser | The relay refused the file's commit for the quota ([RFC 0015, "Stored file bytes"](0015-relay-admission.md#stored-file-bytes)). Any other file waits on its writer instead, and `space.status` reports `fileQuota` ([Files](#files)). |
| `notCacheable` | `space.files.keep` in a browser | The file is above the cache limit, `fileCacheLimit`. The app opens it with `space.files.save` ([Files](#files)). |
| `unavailable` | `space.files.add` of a file above the cache limit in a browser, `space.files.save` | The relay cannot be reached, and the call needs it: a file above the cache limit is uploaded within `add`, and a file that is not local is downloaded by `save`. |
| `fileTooLarge` | writes, `space.files.add` | An inline file is above 256 KiB, or a stored file above 1 GiB; names the limit. Nothing of the write is written, and `add` seals nothing ([RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file); [Files](#files)). |
| `unknownType` | writes | The field's plugin type is not registered in this member's core under the rule the lock names, as in every TypeScript member in v1; names the type id and the rule (2026-11-12, NOC-232; [RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered)). |
| `notAllowed`, `notMember`, `lastAdmin` | `notAllowed` and `notMember` writes and membership calls, `notAllowed` also `db.spaces.create`, `db.account.sign` and `space.discard`; `lastAdmin` `space.leave()` and `members.setRole` | The member's role does not allow it, an update writes an end of an edge ([RFC 0018, "Unique per pair"](0018-model-api-for-placement.md#unique-per-pair)), it is no longer a member, or it is the last admin: `space.leave()` of the space's last admin, and `members.setRole` when the space's last admin lowers its own role (NOC-169). A database waiting to be paired creates no space until its pairing completes, since a genesis carries its creator's certificate and it has none yet: `db.spaces.create` is `notAllowed` (NOC-267; [RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)). `db.account.sign` is `notAllowed` on a database that holds no account key: an agent's paired into an account, a sub-agent's, or one waiting to be paired ([Accounts and devices](#accounts-and-devices)). `space.discard` is `notAllowed` for a space that reached a relay and that this member still belongs to ([Discarding a space's copy](#discarding-a-spaces-copy)). |
| `unknownAccount` | `members.add` | The invitation's account is new to this device and no person confirmed its fingerprint; carries the fingerprint. |
| `invalidCertificate` | `members.add`, `db.account.completePairing` | The invitation's certificate does not hold. It may mean a forged invitation. For `completePairing`: an answer to a member key that a recovery dropped. |
| `alreadyMember` | `members.add` | The invitation's member is a member of the space already. |
| `cursorOfAnotherModel` | `db.find` | The cursor was made under another model or index. |
| `moved` | writes | The object was moved to another space; names the new space, where the write goes instead ([Moving an object](#moving-an-object)). |
| `notSupported` | `space.richText`, a write of `nc.richText.fromMarkdown` | This build of the SDK's core does not hold rich text: it was built without the compiler cfg `ncdb_rich_text`, which the npm package's build and every build of the Rust crates set ([RFC 0013](0013-rich-text.md#an-editor-the-binding); 2026-11-27, NOC-538; NOC-606; NOC-640). |
| `richTextOtherAccount` | the binding's writes, `nc.richText.edit`, `nc.richText.fromMarkdown`, `space.move` and an ad-hoc copy of a written rich-text field | Until a dependency update, only members of the space's creating account write its rich text; a linked per-database account counts as another account wherever its old certificate admitted the member ([RFC 0013](0013-rich-text.md#a-member-of-another-account); Carsten, 2026-11-28, NOC-608). |
| `contentCheckMissing` | `ncEditor` of `@nocentraldb/tiptap`, `NcKeepUnknown` | The editor for a rich-text field leaves out `enableContentCheck`, without which it would delete what its schema does not know ([RFC 0013](0013-rich-text.md#an-editor-that-cannot-show-a-node); 2026-11-27, NOC-538). |
| `vocabularyMismatch` | `ncEditor` of `@nocentraldb/tiptap`, `NcKeepUnknown` | The editor's nodes or marks differ from the field's vocabulary in the lock, in either direction; names the names on each side ([RFC 0013](0013-rich-text.md#an-editor-the-binding); 2026-11-27, NOC-553, NOC-538). |

What syncing finds is never thrown, because no call of the app caused it: a relay refusal, a rejected or parked change, a lost grant or a gap arrives in a report. They arrive while no app call runs, and they are states of the copy, not failures of a call, so reports keep them readable at any time.

## The Rust SDK

The Rust SDK, crate `nocentraldb`, has the same calls in snake case, async, and the same behaviour on every target ([GENESIS.md, principle 7](../../factory/GENESIS.md#principles-in-priority-order)). It reads the lock at build time or at run time; RFC 0005 says typed code can be generated from the lock later, so v1 reads and writes fields by name, with `Value`. That works for every lock today, and generated structs can be added without changing it; typed structs generated from the lock in v1 were not taken:

```rust
use nocentraldb::{Db, OpenOptions, Value};

let db = Db::open(OpenOptions::new(include_str!("../model.lock.json"))
    .path("./data")
    .relay("wss://relay.example.com")).await?;
let project = db.spaces().create().await?;

let result = project.write(|tx| {
    let task = tx.create("tasks", [("title", Value::from("Ship the SDK")), ("priority", Value::from(2))])?;
    tx.update("tasks", task, [("tags", Value::add(["docs"]))])?;
    Ok(())
}).await?;

let page = db.find(db.index("tasks", "byStatusPriority")?.where_eq(["open"]).take(50)).await?;
for task in &page.items {
    let title: Option<&str> = task.get("title")?;
}
let mut live = db.subscribe(db.index("tasks", "byStatusPriority")?.where_eq(["open"]).take(50));
while let Some(page) = live.next().await { /* ... */ }
```

- `Db::open(options)` takes the lock's text; there is no TypeScript model, so the `lockOutOfDate` check does not apply.
- **A query's `where` fields.** `Query::where_eq(values)` fixes them, as `.where(...)` does in TypeScript, since `where` is a keyword in Rust, with `Value::clear()` for an unset field; `Query::equal(values)` is the same call ([RFC 0018, "Named equality and order in an index"](0018-model-api-for-placement.md#r3-named-equality-and-order-in-an-index)).
- **Clearing a field.** `Value::clear()`, a constructor beside `Value::add` and `Value::remove`, clears a field as `null` does in TypeScript: `tx.update("tasks", id, [("due", Value::clear())])` becomes a set (1) with no value ([Field operations per field type](#field-operations-per-field-type)). It clears a basic value, a link or a reference; a set or a list of links has nothing to clear in one value, so a clear of one fails with `invalidValue` (2026-11-12, NOC-277). `Option<Value>` in every write was not taken: it would make every value an `Option` to clear the few fields an app ever clears.
- **A reference.** `Reference { space, id }`, the target's `SpaceId` and `ObjectId`, is the value of an `nc.ref` field, as `{ space, id }` is in TypeScript: `Value::from(Reference::new(space, id))` writes it, `object.get::<Reference>("customer")` reads it, and `Value::clear()` clears it ([Field operations per field type](#field-operations-per-field-type)). The struct is `#[non_exhaustive]`, so a field added later breaks no app, and `Reference::new` makes one. `Reference::from(&object)` makes one of an object the SDK read, its space and id and nothing else of it, so an app writes `Value::from(Reference::from(&project))` (2026-11-27, NOC-573); `Value::from(&Object)` was not taken, so that a `Value` stays a field's value and the conversion says what is kept. An `ObjectId` in a reference field names the written object's own space, and a `Reference` in a link field must name the object's own space; a link refuses one into another space with `InvalidValue`, naming the field ([RFC 0018, "One function, two cases"](0018-model-api-for-placement.md#one-function-two-cases)). It follows `Data`: one type to write and to read (2026-11-16, NOC-354). Not taken: a pair, `Value::from((SpaceId, ObjectId))` and `get::<(SpaceId, ObjectId)>`, which needs no new name but reads less clearly; and the name `Ref`, which abbreviates what the field type spells out.
- **A day and a point in time.** `Date` is the value of an `nc.date` field and `Timestamp` of an `nc.timestamp` field, the SDK's own types, as `Reference` is: `Value::from(Date::new(2026, 11, 21)?)` and `Value::from(Timestamp::from_millis(ms)?)` write them, `object.get::<Date>("doneOn")` and `object.get::<Timestamp>("dueAt")` read them, and `Value::clear()` clears them. `Date` prints and parses as `"YYYY-MM-DD"` and gives `year()`, `month()` and `day()`; `Timestamp` prints as RFC 3339 in UTC, `"2026-11-21T19:08:44.636Z"`, gives `as_millis()`, and converts from and to `std::time::SystemTime` with `TryFrom`, a `SystemTime` rounding down to the millisecond. A value outside the years 1 to 9999, a day that does not exist, an integer in a day or point-in-time field, or a `Date` or `Timestamp` in a field of another type, is `InvalidValue` (2026-11-21, NOC-434). Not taken: the types of `chrono`, `time` or `jiff`, which would tie the SDK's API to another crate's major versions.
- **An inline file.** `InlineFile` is the value of an `nc.file({ inline: true })` field, as `Reference` is of an `nc.ref` field: `InlineFile::new(bytes, media_type)` makes one and refuses more than 256 KiB with `FileTooLarge`, `.name(name)` gives it a name, `Value::from(file)` writes it, `object.get::<InlineFile>("preview")` reads it, with its fields `bytes`, `name` and `media_type` and its length `size()`, and `Value::clear()` clears it. The struct is `#[non_exhaustive]`, so only `new` makes one; a write checks the size again ([Field operations per field type](#field-operations-per-field-type); [RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file)).
- **A stored file.** `File` is the value of an `nc.file()` field, as `InlineFile` is of an inline one: `space.files().add(reader, FileMeta)` seals a stored file from a reader and returns a `File`, `Value::from(file)` writes it, `object.get::<File>("original")` reads it, and `space.files().open(&File)` gives its `FileState`. `keep`, `release` and `info` are the calls of [Files](#files), in snake case. The file key never reaches the app.
- **Where the database lives.** `path(dir)` names a directory the SDK owns: the SDK creates it, and it holds one SQLite file, `nocentraldb.sqlite`, which leaves room for more files later; a `path` that names the SQLite file itself was not taken. The SDK keeps the member key in the platform keystore ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)), in one entry per database: the service `nocentraldb`, whose user is the canonical absolute path of the database directory. It holds the key record RFC 0003 defines. One entry per database leaves nothing to keep in step; a directory that is moved or renamed loses the link to its entry, and opening it then fails rather than draw a new member key silently. A random id stored in the database as the user would survive a move, but a copied database then shares the keystore entry with its original. `key_file(path)` keeps the keys in that file instead, for a headless agent that has no keystore; only the file's permissions protect it. `in_memory()` keeps the database and its keys in memory, for tests: they are gone when the `Db` is dropped. This works the same for a desktop app, a server and an agent in a container, and only an app that asks for a key file gets one. The platform's app data directory, found from an app id, was not taken: it suits apps but rarely servers and agents, and can come later on top; nor was keeping native data in memory only. `Db::open` with neither `path(dir)` nor `in_memory()` is refused with `invalidValue`; with no platform keystore reachable and no `key_file` given, it fails with `keyStoreUnavailable`, whose message names `key_file`, and creates nothing on disk ([Open and close](#open-and-close)). An existing database whose key file or keystore entry is gone, or does not read as a key record, fails with `storageFailed` and draws no new keys: new keys would hold none of the space keys of its spaces, and every space would turn `notFound`. Drawing new keys was not taken, because the database would open but none of its spaces can be read; nor was `keyStoreUnavailable`, whose message names a key file, which does not help a database whose keys were in the keystore.
- **The account key and the member's kind.** A database that is neither paired nor recovered creates an account of its own once and keeps the account key next to the member key ([Accounts and devices](#accounts-and-devices); [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)). `agent()` marks the member as an agent in its certificate; without it, the member is a device.
- **The Rust names.** Besides `Db`, `Space`, `Spaces`, `Transaction`, `Query`, `Page` and `Cursor`, which follow [Terms](#terms), the SDK has `ObjectId`, `SpaceId`, `ChangeId` and `MemberId`, which print and parse as lowercase hex, a member id as 64 digits (2026-11-13, NOC-298); `Object`, a read object, whose `id()`, `space()` and `deleted()` stand for `$id`, `$space` and `$deleted`, whose `get::<T>(name)` reads a field, and whose `target(reference)` gives, for an object of a page through a reference, the target TypeScript reads as `$targets.reference` ([RFC 0018, "An index through a reference, with fields of the referenced object"](0018-model-api-for-placement.md#r2-an-index-through-a-reference-with-fields-of-the-referenced-object); 2026-11-29, NOC-643); `Written`, what `write` returns, with `change` and `ids`; and `page.has_more` for `hasMore`. The names follow the TypeScript names in snake case; `$` cannot start a Rust name, so `$id`, `$space` and `$deleted` become methods.
- **Spaces and their list.** `db.spaces().list()` returns `Vec<SpaceInfo>`, one per space of the member. `SpaceInfo { id: SpaceId, role: Option<Role>, joining: bool, model: Option<SpaceModel> }` gives the member's role in the space, `None` once the member was removed or while no membership of it has been folded yet, whether the member is still joining the space, and whether the space is of the lock's model ([Spaces](#spaces)). A space being joined is in the list too, as [Spaces](#spaces) says: with `joining: true` and `model: None`, and `Spaces::get` answers `ErrorCode::NotFound` for it until it opens. `SpaceInfo` is `#[non_exhaustive]`, so a field added later breaks no app; an app reads its fields and never builds one (Carsten, 2026-11-29, NOC-654). Roles are `Role::{Reader, Writer, Admin}`, the roles of [Invitations and members](#invitations-and-members), and the model is `SpaceModel::{Ours, Another}`, for `"ours"` and `"another"`. Other names, such as `SpaceSummary` or `ListedSpace` for `SpaceInfo`, or `ModelOf` for `SpaceModel`, were not taken. `Spaces::subscribe() -> impl Stream<Item = Vec<SpaceInfo>>` follows the list as [Spaces](#spaces) describes: the current list at once, then each new list when a space is added, starts joining or opens, is left or removed, or its role changes (2026-11-12, NOC-241).
- **Discarding a space's copy.** `Space::discard(Discard { discard_unconfirmed })` discards the copy as [Discarding a space's copy](#discarding-a-spaces-copy) says and returns `NoticeCode::SpaceDiscarded`; `Discard` is a plain struct with `Default`, so `space.discard(Discard::default())` keeps every unconfirmed change. `OpenOptions::discard_when_removed(true)` lets the SDK discard on its own.
- **Invitations and members.** `db.invitation()` returns an `Invitation`, which holds the member id, its two public keys, its certificate and its account's fingerprint, a `Fingerprint`, which `invitation.fingerprint()` gives; no key bytes reach the app ([Invitations and members](#invitations-and-members)). `invitation.member()` gives the member id as a `MemberId`. A `Fingerprint` displays as RFC 0010's 60 digits in twelve blocks of five ([RFC 0010, "The fingerprint"](0010-accounts.md#the-fingerprint)). `Invitation` implements `Display`, which writes its `ncdb-invite-1:` text form, and `FromStr`, so `text.parse::<Invitation>()` reads one and fails with `ErrorCode::InvalidValue` on a text that does not follow [RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation); a function of its own, such as `Invitation::parse`, was not taken, since `FromStr` is how Rust reads a value from text. `Db::member() -> MemberId` gives the database's own member id as soon as it is open, before any space holds the member, a sub-agent's database included; it equals `invitation.member()`, which reads the id of any invitation, one parsed from its text included, and the `id` an admin's `Members::list` shows once it added the member (2026-11-29, NOC-661). `space.members()` returns `Members`, a handle like `db.spaces()`. `Members::add(&Invitation, AddMember) -> Result<Notice, Error>` adds a member and returns its notice, `Notice { code: NoticeCode, text: &'static str }`, with codes such as `NoticeCode::MemberAdded`; `remove`, `set_role` and the other calls that change who can read return the same type, as in TypeScript. `Members::list() -> Result<Vec<MemberInfo>, Error>` gives the current members, each a `MemberInfo { id: MemberId, account: Fingerprint, linked_to: Option<Fingerprint>, kind: MemberKind, role: Option<Role>, is_self: bool }`, `is_self` because `self` is a Rust keyword, and `MemberKind` is `Device`, `Agent` or `SubAgent`, `#[non_exhaustive]` (2026-11-11, NOC-203). `account` is the account the member's certificate names, which a membership written before that account was linked into another keeps ([RFC 0010, "Linking accounts drawn per database"](0010-accounts.md#linking-accounts-drawn-per-database)); `linked_to` is the fingerprint of the account it is linked into, when this database knows the link from its own account's link statements, and `None` otherwise, so that the app can show "linked to" next to the old fingerprint. `MemberInfo` is `#[non_exhaustive]`, so that a later field is no breaking change (2026-11-13, NOC-307 A1). `account` showing the account it is linked into, with the old one in a field of its own, was not taken: an app that compared `account` with a fingerprint a person checked would see it change. Nor was a separate `db.account().linked()` call, which covers only the database's own account. `MemberId` is public and opaque: `Copy`, `Eq`, `Ord`, `Hash` and `Debug`, and it prints and parses as 64 lowercase hex digits (2026-11-13, NOC-298). `Members::remove(MemberId) -> Result<Notice, Error>` returns `NoticeCode::MemberRemoved`, and `Members::set_role(MemberId, Role) -> Result<Notice, Error>` returns `NoticeCode::RoleSet`. An `&Invitation` as the argument of `remove` and `set_role` was not taken, since an admin rarely still holds the invitation of an existing member. `AddMember { role: Role, fingerprint: Option<Fingerprint> }` is a plain struct: without the fingerprint, a member of an account new to the database fails with `ErrorCode::UnknownAccount`, and `Error::fingerprint() -> Option<&Fingerprint>` gives the fingerprint to show. A builder, such as `members().add(&invitation).role(Role::Writer).fingerprint(fingerprint)`, was not taken.
- **The role is required in Rust.** `AddMember.role` is a `Role`, not an `Option<Role>`, so an app passes `Role::Writer` for an agent, where TypeScript lets it leave the role out. An `Option<Role>`, with `None` meaning a writer for an agent and an error for a device, was not taken.
- **Erasures.** `space.erasures()` returns `Erasures`, whose `list()` returns `Vec<Erasure>`, the audit of [Erasures](#erasures) in Rust: `Erasure { shred: ChangeId, state: ErasureState, performer: MemberId, performer_account: Fingerprint, sign_off: Fingerprint, members: Vec<ErasureMember> }`, with `ErasureState::{Final, Provisional, TakenBack, Waiting}`, `ErasureMember { id: MemberId, account: Fingerprint, current: bool, acknowledged: Acknowledged }` and `Acknowledged::{Deleted, Seen, Missing}`. The structs and both enums are `#[non_exhaustive]`, so a value added later breaks no app (2026-11-12, NOC-246).
- **Who wrote a change, and an object's history.** `Space::author(&ChangeId) -> Result<Option<Author>, Error>` and `Space::history(collection, id, HistoryOptions) -> Result<Page<HistoryEntry>, Error>` are `space.author` and `space.history` ([Who wrote a change, and an object's history](#who-wrote-a-change-and-an-objects-history)): `Author { id: MemberId, account: Fingerprint, kind: MemberKind, parent: Option<MemberId>, current: bool }`, `HistoryEntry { change: ChangeId, author: Author, at: Timestamp, action: HistoryAction, fields: Vec<String> }`, `HistoryAction::{Create, Update, Delete, Restore}`, and `HistoryOptions { take: u32, after: Option<Cursor>, order: HistoryOrder }`, whose `Default` takes 50 from the start in `HistoryOrder::Newest`. `Author`, `HistoryEntry` and both enums are `#[non_exhaustive]`, so a value added later breaks no app; `HistoryOptions` is a plain struct, as `DeleteDatabase` is. `Action` alone was not taken, a name too wide for the crate's root.
- `space.write(|tx| ...)` takes a closure that records; it is synchronous for the same reason as in TypeScript.
- `subscribe` returns a `Stream`; dropping it stops it.
- **The change event.** `db.changes()` returns `Changes`, a handle like `db.view()`, whose `subscribe()` returns a `Stream` of `Change { space: SpaceId, collection: String, ids: Vec<ObjectId>, origin: Origin }`, `db.changes.subscribe` in Rust ([Subscribe](#subscribe)). It yields one `Change` per collection each fold touched, in the order of the folds, as TypeScript calls its listener once per collection. `origin` is `Origin::Local` or `Origin::Remote`, for `"local"` and `"remote"`. `Change` is `#[non_exhaustive]`, so a field added later breaks no app (2026-11-23, NOC-506). Not taken: one item per fold with its collections inside, which TypeScript does not have.
- **The sync report.** `db.sync()` returns a `SyncReport`, whose `current()` gives a `SyncStatus` with `connection`, `unconfirmed`, `refused`, `epoch_changed` and `error`, and whose `subscribe()` follows it. `connection` is one of `Connection::Connected`, `Connecting`, `Offline`, `Paused` or `None`, the values of [Sync and status](#sync-and-status). The report is not named `Sync`, which would shadow Rust's `Sync` marker trait. An unknown relay code is `unknown_error` here too ([Sync and status](#sync-and-status)).
- **The space status.** `space.status()` returns a `SpaceStatusReport`, whose `current()` gives a `SpaceStatus` and whose `subscribe()` follows it, as `db.sync()` does with its `SyncReport`. `SpaceStatus` is `#[non_exhaustive]`, so a value added later breaks no app, and it holds the thirteen values of [Sync and status](#sync-and-status) in snake case: `role: Option<Role>`, where `None` means removed or nothing folded yet, as in `SpaceInfo`; `initial_sync_complete: bool`; `behind: u64`; `gaps: Vec<ChangeId>`, the missing dependencies; `parked: BTreeMap<ParkReason, u64>` and `rejected: BTreeMap<RejectReason, u64>`, each reason a `#[non_exhaustive]` enum that names the RFCs' reasons in Rust case: `ParkReason` holds RFC 0002's `UnknownSuite`, `UnknownKind`, `UnknownFormat`, `UnknownPayloadFormat` and `AnotherModel`, another model as a reason of its own ([RFC 0002, "What a member does with a change it receives"](0002-change-and-log-format.md#what-a-member-does-with-a-change-it-receives)), RFC 0005's `UnknownCollection`, `UnknownField` and `UnknownType`, the last for a field whose plugin type and rule the app did not register (2026-11-12, NOC-232; [RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered)), RFC 0004's `UnknownOperation`, `UnknownArgument` and `MalformedArguments` ([RFC 0004, "Operations a member does not understand"](0004-merge-rules-basic-types.md#operations-a-member-does-not-understand)), and `UnknownKey` for an operation that carries an unknown "must understand" key, which RFC 0002's step 7 lists without naming it (2026-11-11, NOC-199), and `RejectReason` holds RFC 0002's `UnknownAuthor`, `BadSignature`, `NotMember`, `NoKey` and `Undecryptable`; `refused: Vec<Refused>`, with `Refused { change: ChangeId, code: String }`, whose code is one of RFC 0007's codes or `unknown_error`, never the relay's own text; `lost_grants: Vec<ChangeId>`, the lost grant changes; `equivocations: Vec<ChangeId>`, the changes that share an author and sequence; `exposed: bool`; `waiting_for_key: bool`; `only_member: bool`; and `provisional_erasures: Vec<ProvisionalErasure>`, with `ProvisionalErasure { change: ChangeId, age: Duration, can_undo: bool, performer: MemberId, notice: Notice }`, the provisional erasures of a space with one account, whose age counts from when this device first held the shred and whose `can_undo` is true on a device of the performer's account that is an admin of the space; `performer` names the member that wrote the shred, so an app can show which device erased, from `members().list()`, and `notice` is the notice `NoticeCode::ErasurePending` with the text "Personal fields were erased on a device of this account. The erasure becomes final after 7 days; until then an admin of this account can take it back.", which the SDK gives on every device of the account (`performer` and the text: pm, 2026-11-12, NOC-234; 2026-11-11, NOC-230; [RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)). Any other shred is final when accepted, so no other shred is provisional and the status lists none; a shred whose causal past has a gap shows in [Erasures](#erasures) as waiting, not here (2026-11-11, NOC-224; [RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)). Next to them, `newest_model: Option<u32>` gives the highest model version the parked changes need. Next to them as well, `bad_person_key_records: Vec<Fingerprint>` names the accounts whose person-key records failed their checks when the member last fetched them: their writer signed them, but they do not unwrap under their generation or their key does not match the commitment in the log, so the member ignores them ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)); in TypeScript it is `badPersonKeyRecords`, the fingerprints as text (2026-11-11, NOC-222). Apart from a provisional erasure's `performer`, the status names no member by its `MemberId`: change ids and fingerprints carry what it needs (2026-11-11, NOC-193); `MemberId` belongs to the member calls ([Invitations and members](#invitations-and-members) above). Not taken: `StatusReport` as the report's name; an operation's unknown "must understand" key counted as `UnknownArgument`, which names a key of the operation's arguments, not of the operation; a `SpaceRole` enum that tells "removed" apart from "nothing folded yet"; reasons as text codes, as `SyncStatus` gives its `error`, which the compiler would not check; `gaps` as a count; and a `LostGrant` with the member and the change, which the status does not need.
- **The view's report.** `db.view()` returns a `ViewReport`, whose `current()` gives a `ViewStatus` and whose `subscribe()` follows it, as `db.sync()` does with its `SyncReport`. `ViewStatus { rebuild: Option<RebuildProgress> }` is `None` while no rebuild runs. `RebuildProgress { folded: u64, total: u64 }` counts frames of the log, and its total grows while changes arrive during the rebuild. Both are `#[non_exhaustive]` (2026-11-11, NOC-227). The rebuild folds into staging tables beside the view, whose names start with `r_`, and keeps no marker of how far it is: a rebuild cut off by a close starts again at the next open ([RFC 0006, "How"](0006-local-view.md#how)) (2026-11-11, NOC-227). Not taken: a percentage, which hides how large the log is; `rebuilding: bool` alone, which shows no progress; and a marker in `meta` that would resume a cut-off rebuild, which would add to the database's format while the old view stays valid until the swap anyway.
- **Erasing a person.** RFC 0003 has an erasure find a person's keys by person id and shred them in every space the performing account can reach ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)); until the work-order RFC, three calls do it in Rust, with two texts the app carries between devices, as it carries invitations and pairing answers (2026-11-15, NOC-326). `db.erasure_request(&object)` returns an `ErasureRequest`: the person is named by one of the person's objects, so the person id never reaches the app, and for each space of this database where its member may write and the person has a person key that is not erased, the request lists the space, the person-key id and the performer, and nothing personal; an object of no person is refused with `ErrorCode::NoPerson`. Its text, through `Display` and `FromStr`, is `ncdb-erase-1:` and unpadded base64url of version 1, the performer's member id, the length of its certificate in two bytes and the certificate as [RFC 0003, "Member certificate"](0003-keys-and-cryptography.md#member-certificate) encodes it, public as in an invitation, the number of entries in two bytes, and each entry's space id and person-key id. On a device of another account, or of the performer's own account where every member of a space belongs to it, `db.account().sign_off(&request)` returns `Signed { sign_offs: SignOffs, not_signed: Vec<SpaceId> }`: it signs each space where its account may sign off by [RFC 0008, "Shred entry"](0008-membership.md#shred-entry), checked against its own copy of the space, and names the others. A space it does not hold, such as one whose members are only agents of the account, it signs only when the request's certificate names the performer, is an agent's and is signed with its own account key: such a sign-off holds only where every member belongs to its account and makes the erasure provisional, and `db.erase` checks it before it writes (pm, NOC-325, carrying out the owner's NOC-326 Q4); a database that holds no account key is refused with `ErrorCode::NotAllowed`. The text of `SignOffs` is `ncdb-sign-off-1:` and unpadded base64url of version 1, the number of entries, and each entry's space id, person-key id, account key and signature. `db.erase(&request, &sign_offs)` returns `Erased { shreds: Vec<ErasedIn>, skipped: Vec<(SpaceId, Skipped)>, notice: Notice }`, with `ErasedIn { space: SpaceId, shred: ChangeId, provisional: bool }`, whose `shred` is the change id `space.erasures().list()` names, and `Skipped::{NoSignOff, NotWriter, NoKey}`. It checks every sign-off against its space first: one that would not hold, or a request of another member, refuses the call with `ErrorCode::InvalidValue`, and nothing is written. Its notice is `NoticeCode::Erased` with the text "The person's personal fields are erased in these spaces. Devices that never come back online, copies made outside the database and unmarked free text keep them; spaces this database does not hold, such as those of other apps or agents of this account, are erased only when the erasure runs there too." `space.erasures().take_back(shred)` takes a provisional erasure back within its 7 days ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)): only an admin of the performer's account may, others are refused with `ErrorCode::NotAllowed`, and a shred that is final, decided or not of the space with `ErrorCode::InvalidValue`; it returns `NoticeCode::TakenBack` with the text "The erasure is taken back in this space, and the person's fields read again; an erasure that another device of the account made final before it saw this take-back still wins, and the person stays erased." (pm, NOC-326). Every struct and enum is `#[non_exhaustive]`. Not taken: `db.work_orders().erase`, which presumes the work-order design; `space.erase`, which leaves the loop over spaces to the app; a public `PersonId`, which could end up in an app's logs; a request entry and a sign-off entry in the log, a format change that belongs to the work-order RFC; and fanning the erasure out to the spaces of the account that this database does not hold, which is a work order: in a space this database holds, the shred reaches every member, and a space it does not hold is erased only when the erasure runs there too.
- **Personal fields.** A personal field is written and read by name, as any field. `tx.create_with(collection, values, Create { same_person_as: Some(object) })` creates an object of the same person as `object`, read from another space, beside `tx.create`, which takes no options; `Create { same_person_as: Option<Object> }` is a plain struct, as `AddMember` is. A personal field whose person link is unset is refused with `ErrorCode::NoPerson`, and one whose person has a person key this device does not hold yet with `ErrorCode::PersonKeyNotHeld` (2026-11-12, NOC-255). `object.erased()` gives the names of the object's erased fields, as `$erased` does (2026-11-12, NOC-244; [Personal fields](#personal-fields)). A builder, such as `tx.create(collection, values).same_person_as(object)`, was not taken, as for `members().add`.
- **Moving an object.** `space.move_objects(&objects, &destination)` is `space.move`, since `move` is a Rust keyword; it gives `cleared_links` and `conflicts` beside the notice `NoticeCode::ObjectMoved`, and a write to a trace fails with `ErrorCode::Moved`. `Object::moved_to()` reads where a trace went. `space.moves()` returns `Moves`, with `later_edits()`, `carry_over(&edits)` and `conflicts()`; a later edit is an `Edit`: `Set`, `Add`, `Remove`, `Delete`, `Restore`, or `Other` for one the SDK cannot write again ([Moving an object](#moving-an-object)).
- Errors are `nocentraldb::Error` with an `ErrorCode` enum whose variants are the codes above in Rust case, such as `ErrorCode::LockOutOfDate`. `Debug` of every type that holds content or a cursor prints `[redacted]` ([RFC 0003, "Keys never reach logs, errors or telemetry"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry)).

## Public names

Every public name this RFC defines or uses, in one place, each with the RFC it builds on. "Named in" marks a name another RFC named already; this RFC only uses it.

**Open and close** (`@nocentraldb/sdk`):

| Name | What it is | Builds on |
| --- | --- | --- |
| `nc.open` | Opens this member's database; options `model`, `lock`, `relay`, `name` (in a browser; 2026-11-12, NOC-274), `persistentStorage` (`"on-open"`, the default this RFC names, or `"on-request"`), `warnings`, `subAgent`, `pairing` (`"request"`), `recover`, `admission` (RFC 0015; 2026-11-23, NOC-493), `inMemory` (in Node.js, and in a browser for tests; NOC-810), `discardWhenRemoved` ([Discarding a space's copy](#discarding-a-spaces-copy)), and in Node.js only `path`, `keyFile`, `agent` | Named in RFC 0006 with `model`, `persistentStorage`, `warnings`: [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports); `lock`: [RFC 0005](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device); `pairing`, `recover`: [RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account); `path`, `keyFile`, `inMemory`, `agent`: [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `db.close` | Closes the database | [RFC 0006, "One writer, many readers"](0006-local-view.md#one-writer-many-readers) |
| `nc.deleteDatabase` | Deletes a closed database with its key on this device; options `name`, `discardUnconfirmed`, `core` ([Deleting a database](#deleting-a-database)) | [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key); [RFC 0006, "The browser"](0006-local-view.md#the-browser) |
| `nc.Error` | The one error class, with `code`, `ids` and `fingerprint` (2026-11-12, NOC-274) | [RFC 0003, "Keys never reach logs, errors or telemetry"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry) |
| `Db`, `Space`, `Tx`, `Invitation`, `Page<T>`, `Query<T>`, `Notice`, `SyncStatus`, `SpaceStatus`, `Durability` | The TypeScript types of a database, a space, a transaction, an invitation, a page and a query of `T`, a notice, and the three reports (2026-11-12, NOC-274) | `Invitation`: [RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation); `Durability`: [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports) |

**Write:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `space.write` | Records a transaction; one change | [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit) |
| `tx.create` | Creates an object; option `samePersonAs` | [RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object); [RFC 0005, "Identifying the person"](0005-schema-and-model-lock.md#identifying-the-person) |
| `tx.update` | Writes fields of an object | [RFC 0004, "The arguments of each operation"](0004-merge-rules-basic-types.md#the-arguments-of-each-operation) |
| `tx.delete` | Deletes an object | [RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object) |
| `tx.restore` | Restores a deleted object | [RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object) |
| `space.create`, `space.update`, `space.delete`, `space.restore` | One-call shorthands of `space.write` | [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit) |
| `nc.add`, `nc.remove` | Field operations on sets and links | [RFC 0004, "Sets"](0004-merge-rules-basic-types.md#sets) |
| `change`, `ids` | What `write` returns | [RFC 0002, "Change ids"](0002-change-and-log-format.md#change-ids) |

**Read and query:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `space.get` | Reads one object | [RFC 0005, "Types for the app"](0005-schema-and-model-lock.md#types-for-the-app) |
| `space.inspect` | Reads one object with conflicts, lost removals and link statuses | [RFC 0004, "Late changes stay identifiable"](0004-merge-rules-basic-types.md#late-changes-stay-identifiable) |
| `space.outcome` | The outcome of one change on one field | [RFC 0004, "Late changes stay identifiable"](0004-merge-rules-basic-types.md#late-changes-stay-identifiable) |
| `value`, `conflicts`, `elements`, `lostRemovals`, `status`, `raw`, `author`, `stamp` | The parts of `inspect` | [RFC 0004, "Late changes stay identifiable"](0004-merge-rules-basic-types.md#late-changes-stay-identifiable) |
| `"ok"`, `"deleted"`, `"missing"`, `"wrongCollection"`, `"moved"` | Link statuses | [RFC 0004, "Resolution"](0004-merge-rules-basic-types.md#resolution) |
| `"ok"`, `"notAccessible"`, `"missing"` | Reference states | [RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space) |
| `"won"`, `"lost"`, `"replaced"`, `"applied"` | Outcomes | [RFC 0004, "Late changes stay identifiable"](0004-merge-rules-basic-types.md#late-changes-stay-identifiable) |
| `nc.Unknown` | A choice option the lock does not list: `{ unknown }` | [RFC 0004, "Value rules per kind"](0004-merge-rules-basic-types.md#value-rules-per-kind) |
| `$id`, `$space`, `$deleted`, `$moved`, `$conflicts`, `$raw`, `$erased` | What a read object carries beyond its fields; `$erased`: (2026-11-12, NOC-244) | [RFC 0005, "Names"](0005-schema-and-model-lock.md#names) |
| `space.version` | The causal version of objects of a space, a string ([The causal version of objects](#the-causal-version-of-objects)) | [RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies) |
| `space.compare`; `"before"`, `"after"`, `"equal"`, `"concurrent"`, `"unknown"` | Compares two versions, and its answers | [RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies) |
| `space.author`; `Author` (`id`, `account`, `kind`, `parent`, `current`) | The member that signed a change, a removed one included ([Who wrote a change, and an object's history](#who-wrote-a-change-and-an-objects-history)) | [RFC 0002, "Author and author sequence"](0002-change-and-log-format.md#author-and-author-sequence) |
| `space.history`; `HistoryEntry` (`change`, `author`, `at`, `action`, `fields`); `"create"`, `"update"`, `"delete"`, `"restore"`; `order`, `"newest"`, `"oldest"` | A page of the changes that wrote an object, with their authors, and its options | [RFC 0002, "The clock"](0002-change-and-log-format.md#the-clock); [RFC 0004, "Tie-break"](0004-merge-rules-basic-types.md#tie-break) |
| `db.find` | Runs a query across the member's spaces | Named in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page) |
| `space.find` | Runs a query of an index scoped to one space | [RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes) |
| `model.<collection>.indexes.<index>` | The handle of a declared index | [RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes) |
| `.where(` | Fixes the index's `where` fields, its equality prefix | [RFC 0018, "Named equality and order in an index"](0018-model-api-for-placement.md#r3-named-equality-and-order-in-an-index) |
| `.equal(` | The same call as `.where(` | [RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes) |
| `.take(` | The page size | Named in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page) |
| `.after(` | Starts after a cursor | Named in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page) |
| `items`, `cursor`, `hasMore` | The parts of a page | [RFC 0006, "Ordered pages"](0006-local-view.md#ordered-pages) |
| `nc.index` | Declares an index; this RFC adds the option `scope` | Named in [RFC 0005, "Public names"](0005-schema-and-model-lock.md#public-names) |
| `scope: "space"` | Index option: the index's first column is the space id | [RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes) |

**Subscribe:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `db.subscribe` | Follows a query's page | [RFC 0006, "Folding"](0006-local-view.md#folding) |
| `space.subscribe` | Follows a query in one space, or one object | [RFC 0006, "Folding"](0006-local-view.md#folding) |
| `db.changes.subscribe` | Ids touched by each fold, and `origin` | [RFC 0006, "Folding"](0006-local-view.md#folding) |

**Spaces and members:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `db.spaces.create` | Creates a space: its genesis | [RFC 0008, "The first change of a space"](0008-membership.md#the-first-change-of-a-space); sketched in [RFC 0003](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `db.spaces.get`, `db.spaces.list` | A space handle; every space of the member | [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) |
| `db.spaces.subscribe` | The space list as a stream: at once, then on every change (2026-11-12, NOC-241) | [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) |
| `db.spaces.createAdHoc` | An ad-hoc space for a sub-agent; options `copy`, the objects the SDK read, `personal`, `local`; gives `space`, `notice`, `copies` as `[{ source, copy }]`, `clearedLinks`, `pluginFieldsNotCopied` (2026-11-16, NOC-351) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space) |
| `space.id` | The space id | [RFC 0008, "What it names"](0008-membership.md#what-it-names) |
| `space.leave` | Removes this member from the space | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `space.sourceOf`, `space.copyOf` | In an ad-hoc space, on the parent only: the source `{ space, id }` of a copy, and the copy of a source (2026-11-16, NOC-351) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space) |
| `space.move` | Moves objects to another space, keeping their ids; gives `notice`, `ids`, `clearedLinks`, `conflicts` | [RFC 0016, "What a move is"](0016-moving-an-object.md#what-a-move-is) |
| `space.references.throughTraces`, `space.references.follow` | The references of a space this member reads through a trace, as `[{ collection, id, field, now: { space, id } }]`, and the one write that follows them, replacing an edge whose end it follows; `follow` gives the write's `change` and `ids`, the new edges' ids (2026-11-29, NOC-622 Q2 A) | [RFC 0018, "An end that moves"](0018-model-api-for-placement.md#an-end-that-moves) |
| `space.moves.laterEdits`, `space.moves.carryOver`, `space.moves.conflicts` | The later edits of moved objects, carrying them over, and two moves at once | [RFC 0016, "Later edits"](0016-moving-an-object.md#later-edits) |
| `objectMoved` | The notice of `space.move` | [RFC 0016, "The SDK call and its notice"](0016-moving-an-object.md#the-sdk-call-and-its-notice) |
| `space.discard` | Deletes this device's copy of a space this member left or was removed from, or of one that never reached a relay, a local ad-hoc space included; option `discardUnconfirmed` ([Discarding a space's copy](#discarding-a-spaces-copy)) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space); [RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key) |
| `db.invitation`, `nc.invitation` | This member's invitation; parses one from text | [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys); [RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation) |
| `db.member`, `invitation.member` | This member's id, readable before any space holds it; the member id of this member's own invitation (2026-11-29, NOC-661) | [Invitations and members](#invitations-and-members) ; [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `space.members.add` | Adds members by invitation; options `role`, `fingerprint` | Sketched in [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `space.members.remove` | Removes a member and rotates the key | Sketched in [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `space.members.setRole` | Raises or lowers a role | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `space.members.list` | The members, with `id`, `account`, `kind`, `role`, `self` | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `space.erasures.list` | The audit of the space's erasures: `shred`, `state`, `performer`, `signOff`, and per member `id`, `account`, `current`, `acknowledged` (2026-11-12, NOC-246) | [RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement) |
| `db.erasureRequest`, `nc.erasureRequest`, `db.account.signOff`, `nc.signOffs` | The request to erase a person and its sign-offs, each a text the app carries (NOC-406) | [RFC 0003, "Account sign-off of a shred"](0003-keys-and-cryptography.md#account-sign-off-of-a-shred) |
| `db.erase`, `space.erasures.takeBack` | Erases the person in every signed space: `shreds`, `skipped`, `notice`; takes a provisional erasure back (NOC-406) | [RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key) |
| `"noSignOff"`, `"notWriter"`, `"noKey"` | Why `db.erase` skipped a space (NOC-406) | [RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key) |
| `"final"`, `"provisional"`, `"takenBack"`, `"waiting"` | States of an erasure (`"waiting"`: 2026-11-20, NOC-392) | [RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account) |
| `"deleted"`, `"seen"`, `"missing"` | What a member acknowledged of an erasure | [RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement) |
| `"reader"`, `"writer"`, `"admin"` | Roles | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `"device"`, `"agent"`, `"subAgent"` | Kinds of member | [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key) |
| `notice` | What a membership call does not do: `{ code, text }`. Every text lives in `texts/`, one file each, with when it shows; a text quoted in this RFC is a copy of it (2026-11-15, NOC-329) | [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `memberAdded`, `memberRemoved`, `roleSet`, `spaceLeft`, `spaceDiscarded`, `adHocSpaceCreated`, `erased`, `takenBack` | Notice codes, each named by the call that returns it (`takenBack`: 2026-11-15, NOC-326) | [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `erasurePending` | The notice of a provisional erasure, which the space status gives on every device of the account, not a call (2026-11-11, NOC-230), with the text "Personal fields were erased on a device of this account. The erasure becomes final after 7 days; until then an admin of this account can take it back." (pm, 2026-11-12, NOC-234) | [RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account) |
| `db.account.identity` | The account's identity, which the app's backend signs an admission for (2026-11-23, NOC-493) | [RFC 0015, "In the SDK"](0015-relay-admission.md#in-the-sdk) |
| `db.account.sign`, `nc.verifyAccountSignature` | The account key signs an app's bytes under the app's context, and anyone verifies it against the account's identity (NOC-858) | [RFC 0003, "Account signature"](0003-keys-and-cryptography.md#account-signature) |
| `db.account.pair`, `db.account.pairingFingerprint`, `db.account.completePairing`, `db.account.removeMember` | Pairing a device or an agent, the fingerprint a person compares first, and removing a lost one | [RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account) |
| `challenge` | The two positions of the recovery code whose words the person types back | [RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code) |
| `confirm` | Confirms that the person stored the recovery code, with two of its words typed back | [RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code) |
| `db.account().recovered()` | `AccountRecovered` on the open that recovered the account, else `None`; the open returns a `Db`, so a method gives the notice (2026-11-13, NOC-289) | [RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code) |

**Files:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `space.files.add` | Seals a stored file and returns it for a `write`; options `name`, `type` | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `space.files.open`, `space.files.subscribe` | A stored file's state and, once local, its bytes through `bytes()`, `blob()` and `stream()`; following the state | [RFC 0022, "What a member sees before the bytes arrive"](0022-files-and-images.md#what-a-member-sees-before-the-bytes-arrive) |
| `"here"`, `"remote"`, `"fetching"`, `"waiting"`, `"erased"`, `"damaged"` | The states of a stored file | [RFC 0022, "What a member sees before the bytes arrive"](0022-files-and-images.md#what-a-member-sees-before-the-bytes-arrive) |
| `space.files.keep`, `space.files.release` | Keeps a local copy of a stored file, or lets it go | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `space.files.info`, `db.files.localSize`, `db.files.subscribe` | What the app's cache needs: a file's size, whether it is local and when it was last opened; the bytes local on this device; each load that finishes or fails | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `space.files.save` | Decrypts a stored file into a sink: a `WritableStream`, in Rust a writer | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `fileCacheLimit` | The option of `nc.open` that sets the largest stored file this device keeps, in bytes; 100 MiB in a browser by default | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `notCacheable`, `unavailable` | Errors of `keep` above the cache limit in a browser, and of a call that needs the relay while it cannot be reached | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `files: "all"` | The option of `nc.open` that keeps every stored file local | [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `fileQuota` | What `space.status` reports when the relay refused an upload for the quota | [RFC 0022, "Cost and quota"](0022-files-and-images.md#cost-and-quota) |

**Sync and status:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `db.sync.current`, `db.sync.subscribe` | The relay connection, as a report | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `db.sync.pause`, `db.sync.resume` | Stop and restart syncing | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `db.sync.isConfirmed`, `db.sync.confirmed` | Whether, and when, the relay holds a change | [RFC 0007, "Push: append signed, encrypted changes"](0007-relay.md#push-append-signed-encrypted-changes) |
| `space.status.current`, `space.status.subscribe` | What a space holds and a read does not show | [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes); [RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model) |
| `db.durability.current`, `db.durability.subscribe`, `db.durability.requestPersistent` | Durability of the copy | Named in [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports) |
| `db.view.current`, `db.view.subscribe` | Progress of a rebuild | [RFC 0006, "What a rebuild costs"](0006-local-view.md#what-a-rebuild-costs) |

**Errors:**

| Name | What it is | Builds on |
| --- | --- | --- |
| `lockOutOfDate`, `modelRefused`, `spaceOfAnotherModel` | Model errors | [RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device) |
| `storageFull`, `storageFailed`, `closed`, `notFound`, `cursorOfAnotherModel` | Errors of the view | [RFC 0006, "Ordered pages"](0006-local-view.md#ordered-pages) |
| `keyStoreUnavailable` | Error of opening: no platform keystore and no key file | [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `storageUnavailable` | Error of opening a database at a name in a browser window without OPFS | [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports) |
| `storageLost` | Error of opening a browser database whose files the browser dropped | [RFC 0006, "What the SDK reports"](0006-local-view.md#what-the-sdk-reports) |
| `invalidValue`, `deprecated`, `noPerson`, `personKeyNotHeld` | Errors of a write | [RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model) |
| `moved` | Error of a write to a moved object | [RFC 0016, "The SDK call and its notice"](0016-moving-an-object.md#the-sdk-call-and-its-notice) |
| `tooLarge` | Error of a write whose one object does not fit into one change | [RFC 0007, "Large changes"](0007-relay.md#large-changes) |
| `fileTooLarge` | Error of a write whose inline file is above 256 KiB, and of `space.files.add` with a stored file above 1 GiB | [RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file); [RFC 0022, "On a member"](0022-files-and-images.md#on-a-member) |
| `unknownType` | Error of a write to a plugin field whose type is not registered | [RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered) |
| `notAllowed`, `notMember`, `lastAdmin`, `unknownAccount`, `invalidCertificate`, `alreadyMember` | Errors of rights and membership | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `unknown_error` | The sync report's `error` for a relay code RFC 0007 does not list | [RFC 0007, "The errors"](0007-relay.md#the-errors) |
| `upload_failed` | The sync report's `error` while a large change's upload URL refuses its upload | [RFC 0007, "Large changes"](0007-relay.md#large-changes) |

**Rust** (`nocentraldb`): every name above in snake case, and:

| Name | What it is | Builds on |
| --- | --- | --- |
| `Db::open`, `OpenOptions` | Opens the database from the lock's text | [RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device) |
| `OpenOptions::path`, `OpenOptions::in_memory` | Where the database lives: a directory, or memory for tests | [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) |
| `Space::discard`, `Discard`, `OpenOptions::discard_when_removed` | `space.discard` and `discardWhenRemoved` in Rust ([Discarding a space's copy](#discarding-a-spaces-copy)) | [RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key) |
| `OpenOptions::key_file` | A key file for a headless agent without a keystore | [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `delete_database`, `delete_database_with`, `DeleteDatabase` | `nc.deleteDatabase` in Rust, at the directory `OpenOptions::path` named; `DeleteDatabase { discard_unconfirmed, key_file }` holds the options ([Deleting a database](#deleting-a-database)) | [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `Db::sync`, `SyncReport` | The relay connection, as a report: `current()` and `subscribe()` | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `SyncStatus` | What `current()` gives: `connection`, `unconfirmed`, `refused`, `epoch_changed`, `error` | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `Connection` | `Connected`, `Connecting`, `Offline`, `Paused`, `None` | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `Space::status`, `SpaceStatusReport` | A space's status, as a report: `current()` and `subscribe()` | [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes); [RFC 0008, "The cutoff"](0008-membership.md#the-cutoff) |
| `SpaceStatus` | What `current()` gives: the thirteen values of `space.status` in snake case, `newest_model` and `bad_person_key_records` | [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes); [RFC 0008, "The cutoff"](0008-membership.md#the-cutoff) |
| `ParkReason`, `RejectReason` | Why a change or operation is parked or rejected, in Rust case | [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes); [RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model) |
| `ProvisionalErasure` | A provisional erasure of a space with one account: `change`, `age`, `can_undo`, `performer` and `notice`, the notice `NoticeCode::ErasurePending` | [RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account) |
| `Refused` | A change of this member the relay refused: `change` and `code` | [RFC 0007, "The errors"](0007-relay.md#the-errors) |
| `Db::view`, `ViewReport` | The view's own report: `current()` and `subscribe()` | [RFC 0006, "What a rebuild costs"](0006-local-view.md#what-a-rebuild-costs) |
| `ViewStatus`, `RebuildProgress` | Whether a rebuild of the view runs, and how far it is: `folded` of `total` frames | [RFC 0006, "What a rebuild costs"](0006-local-view.md#what-a-rebuild-costs) |
| `OpenOptions::plugin` | Hands a plugin's field types to the core; called once per plugin | [RFC 0011, "Handing plugins to the core"](0011-plugin-field-types.md#handing-plugins-to-the-core) |
| `Data` | A plugin field's read value and write intent, read with `get::<Data>` and written with `Value::from` | [RFC 0011, "The data a plugin reads and writes"](0011-plugin-field-types.md#the-data-a-plugin-reads-and-writes) |
| `OpenOptions::agent` | Certifies the member as an agent | [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key) |
| `Space`, `Spaces` | A space handle; what `db.spaces()` returns | [RFC 0008, "What it names"](0008-membership.md#what-it-names) |
| `Spaces::list`, `SpaceInfo` | Every space of the member: `id`, `role`, `model` | [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) |
| `Spaces::subscribe` | The space list as a stream of `Vec<SpaceInfo>` | [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) |
| `SpaceModel` | `Ours`, `Another`: whether a space is of the lock's model | [RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device) |
| `Role` | `Reader`, `Writer`, `Admin` | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `Db::invitation`, `Invitation`, `Fingerprint` | This member's invitation, written with `Display` and read with `FromStr` as RFC 0003's text form, and its account's fingerprint, shown as 60 digits | [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys); [RFC 0010, "The fingerprint"](0010-accounts.md#the-fingerprint) |
| `Db::member`, `Invitation::member` | This member's `MemberId`, readable before any space holds it; the member id of any invitation (2026-11-29, NOC-661) | [Invitations and members](#invitations-and-members) ; [RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) |
| `Space::members`, `Members`, `Members::add`, `AddMember` | The members of a space; adds one by invitation, with `role` and `fingerprint` | [RFC 0003, "Sharing a space key with a new member"](0003-keys-and-cryptography.md#sharing-a-space-key-with-a-new-member) |
| `Members::remove`, `Members::set_role` | Removes a member; raises or lowers its role. Both take a `MemberId` and return a `Notice` | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `Members::list`, `MemberInfo`, `MemberId`, `MemberKind` | The current members: `id`, `account`, `linked_to`, `kind`, `role`, `is_self`; the member id, 64 lowercase hex digits; `Device`, `Agent`, `SubAgent` | [RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights) |
| `Space::erasures`, `Erasures`, `Erasures::list` | The audit of a space's erasures, as `Vec<Erasure>` | [RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement) |
| `Db::erasure_request`, `ErasureRequest`, `Account::sign_off`, `Signed`, `SignOffs` | The request to erase a person and its sign-offs, each with a text form (2026-11-15, NOC-326) | [RFC 0003, "Account sign-off of a shred"](0003-keys-and-cryptography.md#account-sign-off-of-a-shred) |
| `Db::erase`, `Erased`, `ErasedIn`, `Skipped` | Erases the person in every signed space: `shreds`, `skipped`, `notice`; `NoSignOff`, `NotWriter`, `NoKey` (2026-11-15, NOC-326) | [RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key) |
| `Erasures::take_back` | Takes a provisional erasure back, returning `NoticeCode::TakenBack` (2026-11-15, NOC-326) | [RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account) |
| `Erasure`, `ErasureState` | One erasure: `shred`, `state`, `performer`, `performer_account`, `sign_off`, `members`; `Final`, `Provisional`, `TakenBack`, `Waiting` | [RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement) |
| `ErasureMember`, `Acknowledged` | A member of an erasure's audit: `id`, `account`, `current`, `acknowledged`; `Deleted`, `Seen`, `Missing` | [RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement) |
| `Notice`, `NoticeCode` | What `Members::add` and the other membership calls return: `code` and `text`, such as `NoticeCode::MemberAdded` or `NoticeCode::RoleSet` | [RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys) |
| `OpenOptions::pairing`, `OpenOptions::recover`, `Db::account`, `Account`, `PairKind`, `Paired`, `PairingAnswer`, `Removed`, `RecoveryCode` | Accounts in Rust (2026-11-12, NOC-273) | [RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account) |
| `OpenOptions::admission`, `Account::identity` | Admission in Rust (2026-11-23, NOC-493) | [RFC 0015, "In the SDK"](0015-relay-admission.md#in-the-sdk) |
| `Account::sign`, `verify_account_signature` | The account signature in Rust (NOC-858) | [RFC 0003, "Account signature"](0003-keys-and-cryptography.md#account-signature) |
| `OpenOptions::relay_with` | The relay by the app's function that gives its URL, called before each connect (2026-11-23, NOC-496) | [RFC 0007, "Island mode"](0007-relay.md#island-mode) |
| `OpenOptions::sub_agent` | Opens a sub-agent's database: no account, no recovery code, no account space, no space of its own; its invitation is RFC 0003's version 3, and an agent's `Members::add` signs its certificate (2026-11-15, NOC-320 Q1, Q2, Q10, Q11) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space) |
| `Spaces::create_ad_hoc`, `AdHoc`, `AdHocCreated`, `NoticeCode::AdHocSpaceCreated` | `db.spaces.createAdHoc`: `AdHoc { copy, personal, local }`, the objects to copy as `Vec<Object>`; `AdHocCreated { space, notice, copies, cleared_links, plugin_fields_not_copied }`, each source and its copy in the order of `copy`. `personal` and `local` are refused with `NotAllowed` until their own tickets (2026-11-15, NOC-320 Q3, Q4, Q6, Q7, Q8, Q10) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space) |
| `Space::move_objects`, `Object::moved_to`, `Space::moves`, `Moves`, `Edit`, `NoticeCode::ObjectMoved`, `ErrorCode::Moved` | `space.move` and `space.moves`: `move_objects` gives `ids`, `cleared_links`, `conflicts` and the notice; `Moves` has `later_edits`, `carry_over` and `conflicts`; `Edit::{Set, Add, Remove, Delete, Restore, Other}` | [RFC 0016, "The SDK call and its notice"](0016-moving-an-object.md#the-sdk-call-and-its-notice) |
| `Space::references`, `References::through_traces`, `References::follow`, `StaleReference` | `space.references`: `through_traces()` gives `Vec<StaleReference>`, with `StaleReference { collection, id, field, now: Reference }`, `#[non_exhaustive]`; `follow(&stale)` gives `Written` (Carsten, 2026-11-29, NOC-622 Q3) | [RFC 0018, "An end that moves"](0018-model-api-for-placement.md#an-end-that-moves) |
| `Space::source_of`, `Space::copy_of` | On the parent only: the source space and object of a copy, and the copy of a source; `None` on any other database (2026-11-15, NOC-320 Q4, Q5) | [RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space) |
| `Transaction` | What a write's closure records on | [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit) |
| `Transaction::create_with`, `Create` | `create` with options: `Create { same_person_as }`, the object of the same person in another space (2026-11-12, NOC-244) | [RFC 0005, "Identifying the person"](0005-schema-and-model-lock.md#identifying-the-person) |
| `Query`, `Page`, `Cursor`, `page.has_more` | A query, a page, its cursor, and whether more follow | [RFC 0006, "Ordered pages"](0006-local-view.md#ordered-pages) |
| `ObjectId`, `SpaceId`, `ChangeId`, `MemberId` | The ids, printed and parsed as lowercase hex | [RFC 0002, "Object ids"](0002-change-and-log-format.md#object-ids) |
| `Object` | A read object: `id()`, `space()`, `deleted()`, `erased()`, `get::<T>(name)` | [RFC 0005, "Types for the app"](0005-schema-and-model-lock.md#types-for-the-app) |
| `Written` | What `space.write` returns: `change` and `ids` | [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit) |
| `Value`, `Value::add`, `Value::remove`, `Value::clear` | A field value, set operations, and the clear of a field (`Value::clear`: 2026-11-12, NOC-277) | [RFC 0004, "The arguments of each operation"](0004-merge-rules-basic-types.md#the-arguments-of-each-operation) |
| `Date`, `Date::new`, `Date::year`, `Date::month`, `Date::day` | The value of an `nc.date` field: a calendar day of the years 1 to 9999, `"YYYY-MM-DD"` as `Display` and `FromStr` (2026-11-21, NOC-434) | [RFC 0005, "Days and points in time"](0005-schema-and-model-lock.md#days-and-points-in-time) |
| `Timestamp`, `Timestamp::from_millis`, `Timestamp::as_millis` | The value of an `nc.timestamp` field: a point in time to the millisecond, in UTC, RFC 3339 as `Display`, and `TryFrom` `SystemTime` both ways (2026-11-21, NOC-434) | [RFC 0005, "Days and points in time"](0005-schema-and-model-lock.md#days-and-points-in-time) |
| `InlineFile` (`bytes`, `name`, `media_type`), `InlineFile::new`, `InlineFile::name`, `InlineFile::size` | The value of an `nc.file({ inline: true })` field: its bytes, its optional name and its media type; `new` refuses more than 256 KiB with `FileTooLarge` | [RFC 0022, "The inline file"](0022-files-and-images.md#the-inline-file) |
| `File`, `FileMeta`, `FileState`, `space.files().add(reader, FileMeta)`, `space.files().open(&File)` | The value of an `nc.file()` field; the name and media type `add` takes; a stored file's state; sealing a stored file from a reader; reading its state | [RFC 0022, "What changes for developers"](0022-files-and-images.md#what-changes-for-developers) |
| `Reference`, `Reference::new`, `Reference::from(&Object)` | The value of an `nc.ref` field: the target's `space` and `id`, written with `Value::from` and read with `get::<Reference>` (2026-11-16, NOC-354); `Reference::from` takes them from an object the SDK read (2026-11-27, NOC-573) | [RFC 0004, "References"](0004-merge-rules-basic-types.md#references) |
| `Version`, `Order` (`Before`, `After`, `Equal`, `Concurrent`, `Unknown`) | The causal version of objects, its text, and the answer of `Space::compare` ([The causal version of objects](#the-causal-version-of-objects)) | [RFC 0002, "Dependencies"](0002-change-and-log-format.md#dependencies) |
| `Space::author`, `Space::history`, `Author`, `HistoryEntry`, `HistoryAction` (`Create`, `Update`, `Delete`, `Restore`), `HistoryOptions`, `HistoryOrder` (`Newest`, `Oldest`) | Who signed a change, and an object's history, in Rust ([Who wrote a change, and an object's history](#who-wrote-a-change-and-an-objects-history)) | [RFC 0002, "Author and author sequence"](0002-change-and-log-format.md#author-and-author-sequence) |
| `db.index` | The handle of a declared index, by collection and name | [RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes) |
| `Error`, `ErrorCode`, `Error::fingerprint` | The error, its codes, and the fingerprint `UnknownAccount` carries; every message lives in `texts/`, one file each, with when it shows (2026-11-15, NOC-329) | [RFC 0003, "Keys never reach logs, errors or telemetry"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry) |

## How this RFC is tested

`scripts/rfc-0009.test.mjs` and `scripts/rfc-0009-integrated.test.mjs`, run by `repo:test` in `pnpm gates`, check that this file exists, links to RFC 0001 to 0008 and GENESIS.md, that every relative link and its anchor resolve, links from other files included, that it has a section for every part NOC-64 names, that it reads as a fresh text whose choices each name why and the options not taken (`scripts/rfc-0009-fresh.test.mjs`), that every SDK name its TypeScript examples use is listed under [Public names](#public-names) and every row there links the RFC it builds on, that it shows the Rust SDK, and that the [RFC index](README.md) lists it. The design itself is tested where it is built: the Rust SDK's calls in `crates/nocentraldb`, and each call against the convergence harness and the view, natively and in the browser, as it is built.

## How this RFC relates to the others

[RFC 0005](0005-schema-and-model-lock.md) names the schema functions and `model.lock.json`. [RFC 0006](0006-local-view.md) names `db.durability` and the options of `nc.open` ([RFC 0006, "Durability of a browser copy"](0006-local-view.md#durability-of-a-browser-copy)). [RFC 0010](0010-accounts.md) designs accounts, and names the calls of pairing and recovery. [RFC 0001](0001-nocentraldb.md#the-design-in-one-page) shows `db.find` with `take` and `after`. [RFC 0002](0002-change-and-log-format.md) defines the change a write becomes, [RFC 0004](0004-merge-rules-basic-types.md) how each field merges and what a read can show, [RFC 0003](0003-keys-and-cryptography.md) and [RFC 0008](0008-membership.md) the keys, roles and members, and [RFC 0007](0007-relay.md) the relay.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0009` lists each decision whose topics name `rfc-0009`, with its date and its file.
