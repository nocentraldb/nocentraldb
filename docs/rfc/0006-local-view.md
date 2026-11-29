# RFC 0006: The local view on SQLite, natively and in the browser

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-12

This RFC defines how the core turns a space's log into the local view an app reads: how changes are folded into SQLite tables as they arrive, how the view is rebuilt from the log, how a query runs only through declared indexes and pages with a cursor, and how the same Rust code does all of this natively and in a web browser with the data stored in the browser.

It builds on [RFC 0001](0001-nocentraldb.md), which promises that every member folds its log into a local SQLite view and that reads never leave the device, and on the log of [RFC 0002](0002-change-and-log-format.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0006: The local view on SQLite](https://github.com/nocentraldb/nocentraldb/discussions/146), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built: the fold, the rebuild, declared indexes and ordered pages, natively and in the browser on `opfs-sahpool`, with the owning tab and `db.durability`. Not built: the TypeScript SDK's native addon for Node.js, the Derive step of computed fields, and folding or restoring changes received directly from another member.

**Out of scope.** Computed fields and views (a later RFC); this RFC only names where they plug into the fold. Encrypting the database file on the device, beyond saying why v1 relies on the device ([What the view stores in plaintext](#what-the-view-stores-in-plaintext)). Compaction and snapshots (a later RFC). The sync protocol with the relay ([RFC 0007](0007-relay.md)).

## The ideas behind this RFC

These ideas carry this RFC:

- **The log is the truth; the view is computed from it.** Each member keeps the log of every space it belongs to. The data an app reads lives in the local view, an SQLite database the core computes from the log. If the view is lost or damaged, or the model changes in a way the view cannot follow in place, the core rebuilds it from the log.
- **The fold.** When a change arrives, the core checks it, decrypts it in memory, applies each edit through its field type's merge rule and writes the result into a table row, all in one transaction.
- **Reads never wait for the network.** An app reads only from the view on its own device. The read path has no network code in it, so a read is as fast as a local database and works offline.
- **Queries only through declared indexes.** The model declares the indexes an app may query by. The core generates the SQL, so every query uses its index and costs only its result. Apps write no SQL.
- **Pages from a cursor.** Results come in index order. A cursor marks the last row of a page, and the next page starts after it.
- **One code base, natively and in the browser.** The same Rust code runs with SQLite on desktop and mobile, and in the browser as WebAssembly, with the database in the browser's private file system (OPFS).
- **Plaintext on the device.** The view holds the decrypted data, so a member's device holds the content of its spaces in readable form. This RFC says what that means for a lost device.

The sections below define each part.

## Summary

| Question                                   | Answer                                                                                                                                                                      |
| ------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Where does the view live?                  | In one SQLite database per member on a device, next to that member's log (RFC 0002). The log is the source of truth; the view is computed from it and can always be rebuilt.         |
| How do changes get in?                     | The fold: append the frame, decrypt it in memory, apply each operation through its field type, write the read value into a table row, all in one SQLite transaction.        |
| How is the view rebuilt?                   | From the frames in the log, into fresh tables, swapped in by one transaction. Triggered by a model change (a new rule version included), a new view format, or a damaged view. |
| How does an app query?                     | Only through an index the model declares. The core generates the SQL; there is no raw SQL for apps. Every generated query is checked to use its index.                       |
| How does an app page?                      | Keyset pagination: the cursor is the index key of the last row, and the next page is "the rows after this key", in index order.                                             |
| Which SQLite natively?                     | `rusqlite` with SQLite compiled from source (`bundled`), pinned, on desktop and mobile.                                                                                    |
| Which SQLite in the browser?               | The same `rusqlite`, backed by `sqlite-wasm-rs` (SQLite compiled to `wasm32-unknown-unknown`) and the `opfs-sahpool` VFS of `sqlite-wasm-vfs`, in a dedicated Web Worker.   |
| Which SQLite in Node.js?                   | The native one: the TypeScript SDK runs the core as a native addon that wraps the Rust SDK, and falls back to the browser's wasm core where no prebuilt binary exists.        |
| Does it work in a browser?                 | Yes. [The spike](#the-spike) showed it in Chromium, and the view's tests now run in Playwright's Chromium, Firefox and WebKit (NOC-174). The official build's `opfs-sahpool`, which `sqlite-wasm-vfs` ports to Rust, also works in branded Safari on iOS and macOS ([NOC-33's findings](../browser-storage.md#findings)); the Rust port has not been checked there. |
| What is in plaintext on the device?        | Every decrypted field value of every space the member belongs to, its merge state and its indexes. Keys are not in the database. See [what that means for a lost device](#what-the-view-stores-in-plaintext). |
| Can a read wait for the network?           | No. The read path has no network code in it.                                                                                                                                |
| How durable is a browser copy?             | The browser may delete it, with the member key and the changes the relay has not confirmed. The SDK reports it in `db.durability`. See [Durability of a browser copy](#durability-of-a-browser-copy). |

## Terms

- **Log.** A member's append-only record of the changes of its spaces, as exact frames, in the table `log` (RFC 0002, "The log on disk").
- **Frame.** The exact bytes of one change: header, ciphertext, signature (RFC 0002).
- **Fold.** Applying changes from the log to the view. The fold is the only writer of the view.
- **View.** Everything in the database except the log: one table per collection, the field types' merge state, indexes, and the bookkeeping this RFC defines. The app reads only the view (GENESIS.md, principle 6).
- **Read value.** What a field type says an app reads for a field, given its merge state (RFC 0004: for a basic value, the winning write).
- **Merge state.** What a field type keeps to compute the read value and stay convergent (RFC 0004: for a basic value, the live writes and the replaced ids).
- **Control change.** A change of kind 1 in RFC 0002, with a body [RFC 0008](0008-membership.md#the-control-bodies) defines: the genesis, a membership entry, a key envelope, a key chain entry, a person-key entry, a shred entry or an acknowledgement. It carries no content.
- **Rejected.** A change kept in the log but not folded because it failed a check: its signature, its author's membership at its key generation, or its decryption. The log state and its reasons are defined in [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes). A rejected change **waits** for a control change of its space that may let it pass.
- **Declared index.** An index declared in `model.lock.json`. RFC 0005 defines the declaration. This RFC needs only three things from it: the collection, the ordered list of fields with a direction each, and which leading fields a query must fix with equality.
- **Cursor.** In this RFC, a **page cursor**: the position after the last row of a page in a declared index. Not to be confused with the relay cursor of RFC 0002, which this RFC calls the **relay position**.
- **Target.** A platform the core runs on: native desktop (macOS, Linux, Windows), native mobile (iOS, Android), or a browser (Chromium-based, Firefox, Safari).

## Where the view lives

Each member on a device has one SQLite database. It holds the log of every space the member belongs to (RFC 0002) and the view folded from it. A device with two members, for example a person and an agent that runs as its own member, has two databases: the agent's database holds only the agent's spaces, so the agent never sees more than its spaces (GENESIS.md, "Never give an agent more than its spaces").

One database per member, rather than one per space, lets a declared index span all of a member's spaces: "my next 50 tasks across every project" is one range lookup, not one per space. Every row carries its space id, so leaving a space deletes the rows of that space. One database per space was not taken: an index could not span spaces, so that query would be one query per space and a merge in memory.

The database contains these kinds of tables. The names are illustrative; the exact layout is not a stable format. Only the log (RFC 0002) is a stable on-disk format. The view's tables are internal to the core, versioned in `meta`, and a new core may rebuild them: the view can always be rebuilt from the log, and apps never see the tables, since there is no raw SQL. A stable layout, versioned and migrated like the log, was not taken: it would freeze the implementation without protecting any data.

```text
log                 RFC 0002: the frames, the source of truth
meta                view format version, model hash, the stored lock, per space the relay position
c_<collection>      one row per object: space id, object id, one column per field's read value
fs_<collection>     merge state per object and field, as the field type encodes it (opaque bytes)
ix_<collection>_*   one SQLite index per declared index on c_<collection>
control             per space: RFC 0008's control state, and which key generations are held
parked, gaps        RFC 0002: changes stored but not folded, and dependencies not yet received
confirmed_accounts  the accounts whose fingerprint a person confirmed; no part of the view
shreds_held         when this device first held each shred; no part of the view
ad_hoc_copies       on a parent agent, which object each copy in an ad-hoc space came from; no part of the view
```

- **`c_<collection>`** has the primary key `(space id, object id)`. A field's column holds its read value in an SQLite type the field type names: `INTEGER`, `REAL`, `TEXT` (UTF-8) or `BLOB`. A field whose type has no single value that can be sorted (rich text, a set) has a column only if its type defines a sortable projection, such as the number of elements; otherwise the read value is served from `fs_<collection>`.
- **`fs_<collection>`** holds, per `(space id, object id, field)`, the field type's merge state, encoded by the field type itself. The core does not interpret it; this is what lets a plugin field type keep any state it needs (RFC 0004, "The plugin contract"). Losing writes that the app can read (RFC 0004's conflicts, RFC 0002's concurrent losers) live in this state, so they survive a rebuild like everything else.
- **`meta`** lets the core decide on open whether the view still matches the code and the model ([Rebuilding the view](#rebuilding-the-view)). It also keeps the newest lock the database has been opened with, which the check on the device runs against ([RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device)): under the key `lock`, as canonical JSON, the bytes `ncdb model build` writes ([RFC 0005, "Canonical form"](0005-schema-and-model-lock.md#canonical-form)), written in the transaction that opens the view, so an open that fails leaves the stored lock as it was. The lock is one more row in a table the view already had, and the view's tables are internal, so the view format version stays 2: RFC 0005 says that the SDK stores the lock in the local database, and one row costs nothing more. A database written before the view kept its lock (#134) holds no lock: it opens only with a lock whose model folds its view as it is, the model hash in `meta` unchanged, and keeps that lock from then on. With any other lock, `nc.open` refuses with `modelRefused` and writes nothing; the error names no refused change, since there is no stored lock to compare with. For the same reason, such a database takes and keeps a lock whose `model.id` differs from the one it was written with, as long as the model hash is unchanged. A table of its own for the lock was not taken: cleaner to extend, with the same cost otherwise. Raising the view format version was not taken either: every existing database would be refused until a rebuild of the view exists.
- **`confirmed_accounts`** holds each account whose fingerprint a person confirmed when adding one of its members, so that adding another member of it needs no fingerprint ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)): `account_key BLOB PRIMARY KEY NOT NULL`, the account's 32-byte Ed25519 public key, and `confirmed_at INTEGER NOT NULL`, the first confirmation in milliseconds since the Unix epoch, in a `STRICT` table. A second confirmation keeps the first time. Only an add that succeeds records an account: a refused add records nothing, and the database's own account is never recorded. The table sits in the same file but is no part of the view: no fold computes it, so folding the log again and a rebuild leave it alone, like `log`. It is created with `CREATE TABLE IF NOT EXISTS` on every open, so a database from before gains it, empty, and a core that does not know it ignores it; the view format version stays 2, as for the stored lock. Raising the view format version to 3 was not taken: every older core would refuse the file, although nothing in it changed for that core. The cost of staying at 2 is that a core from before the table, after a downgrade, asks for a fingerprint again. The confirmation is written in its own transaction after the add, so a crash between them loses it and the next add asks again; nothing lists or forgets a confirmed account yet.
- **`shreds_held`** holds when this device first held each shred, so that a provisional erasure's age, and the 7 days after which a device of the performer's account finalizes it, count on this device's own clock: control changes carry no clock ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account); [RFC 0009, "Sync and status"](0009-sdk-api.md#sync-and-status)). Its columns are `space_id BLOB NOT NULL`, `change_id BLOB NOT NULL`, the shred, and `held_at INTEGER NOT NULL`, in milliseconds since the Unix epoch, with the primary key `(space_id, change_id)`, in a `STRICT` table; noting a shred again keeps the first time. Like `confirmed_accounts`, it is no part of the view, is created with `CREATE TABLE IF NOT EXISTS` on every open, and leaves the view format version as it is. A device that joins later, or a fresh install, starts the count again, so the age comes late, never early (the owner's NOC-218 A; the table: pm, 2026-11-12, NOC-234).
- **`ad_hoc_copies`** holds, on the parent agent only, which object of which space each copy in an ad-hoc space came from: `(space id, copy id, source space id, source id)`. No fold can compute it, and the sub-agent must never learn a source's id, so it never syncs, and a rebuild keeps it (2026-11-15, NOC-320; [RFC 0009, "Sub-agents and ad-hoc spaces"](0009-sdk-api.md#sub-agents-and-ad-hoc-spaces)).

## Folding

The fold turns a frame in the log into rows of the view. A member folds every change the moment it is appended, whether it came from the relay, directly from another member in island mode, or from the member's own write. The same code path handles all three.

### One change

Every change goes through the seven steps of [RFC 0002, "What a member does with a change it receives"](0002-change-and-log-format.md#what-a-member-does-with-a-change-it-receives), in that order and in one SQLite transaction. That section defines the steps and the state each one leaves a change in; this RFC says what the view does at each:

1. **Decode and append** (RFC 0002's step 1). A frame that is not well-formed or not canonical is not appended. Otherwise insert the frame into `log` ([RFC 0002](0002-change-and-log-format.md#the-log-on-disk)). If the change id is already there, stop: a duplicate changes nothing.
2. **Check and decrypt** (steps 2 to 6). Understand the header, verify the signature, check that the author is a member at the change's key generation, decrypt the payload in memory, understand the payload. The checks use the control state this member holds now ([Control changes and changes that wait for them](#control-changes-and-changes-that-wait-for-them)). A change that stops here changes nothing in the view:
   - An unknown suite, kind, header format or payload format leaves it **parked**, as before.
   - An unknown author, a bad signature, an author who is not a member, a missing key envelope ("no key") or a payload that does not decrypt leaves it **rejected**, with that reason ([RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes)). A missing key envelope is "rejected, no key", not parked.
   - A control change stops after the membership check: it has no payload to decrypt, and it folds as the next section says.
3. **Fold, operation by operation** (step 7, [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit)). For each operation, in the order of the change:
   1. Look up the collection and field in the member's `model.lock.json`. If either is unknown, or the operation carries an unknown "must understand" key, park that operation alone and go on with the next.
   2. Load the field's merge state from `fs_<collection>` (empty for a new object).
   3. Call the field type's apply function with the state and the operation; it returns the new state (RFC 0004, "The plugin contract").
   4. Write the new state back, and write the field type's read value into the field's column of `c_<collection>`.
4. **Derive.** Update what depends on the rows this change touched. Today that is the values an index through a reference keeps beside each referencing object ([Indexes through a reference](#indexes-through-a-reference)); the later RFC on computed fields and views plugs its own in here. It runs inside the same transaction, so a reader never sees a row without what is derived from it.
5. **Mark** the log entry as folded and commit.
6. **Notify.** After the commit, hand the set of touched `(collection, space id, object id)` to the subscriptions, which re-run the queries that read those rows. A row whose through values Derive changed counts as touched in its own space, which may be another space than the change's. Notifications carry ids, never values.

The plaintext from step 2 exists only in memory and in the columns and state written in step 3. It is never written to a log, an error or telemetry ([RFC 0003, "Keys never reach logs, errors or telemetry"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry)).

Because appending and folding are one transaction, the log and the view agree after a crash: a change is in both or in neither (RFC 0002).

### Control changes and changes that wait for them

Some changes carry no content: the control changes of RFC 0002 (kind 1), whose bodies RFC 0008 defines. They decide whether other changes can be checked and decrypted, so the fold handles them first-class, and the order in which they arrive must not change the result.

**The control state.** The view keeps a `control` table set per space that holds RFC 0008's control state: the genesis; each member's public keys, certificate and role; its accepted grants with their from generations and its accepted revocations with their cutoffs; the generation graph, with each generation's previous generations and envelopes; the person-key entries, with each person key's commitment and newest record; and the shred entries and their acknowledgements. It also records which key generations this member holds an envelope for ([RFC 0008, "The function"](0008-membership.md#the-function)). Key material itself is never in the database; the SDK keeps it in the platform keystore ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)). Like every field's merge state, the control state is a function of the set of control changes the member holds: it is RFC 0008's `resolve` of that set, and it does not depend on their order. The `control` table's layout is not a stable format ([Where the view lives](#where-the-view-lives)).

**How each control change folds,** in the same transaction as any change (steps 1, 2, 5 and 6 above; steps 3 and 4 are replaced by this):

| Control change          | What the fold does                                                                                                                                                                              |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Genesis, membership entry, key chain entry, person-key entry | Adds it to the set of control changes. The control state is then recomputed through `resolve` from every control change the member holds, so a control change that arrives late can change the verdict of one accepted before. |
| Key envelope            | If it is for this member, the SDK unwraps it into the keystore, and the control state records that this generation's key is held. Envelopes for other members are kept in the log and not opened. |
| Shred entry             | Records the person key as shredded. The fold erases that person's personal fields from the view at once, in every object of the space, and the member writes a "seen" acknowledgement. The member also deletes its copy of the key at once and writes a "deleted" acknowledgement ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted); [RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). No later change can reject an accepted shred, so the key never has to come back. |
| Acknowledgement         | Records which member saw which shred, and which deleted its copy of the key, for the audit.                                                                                     |

**Re-checking.** Whenever the member appends a control change of a space, it checks the rejected changes of that space again from step 3 of RFC 0002, in the same transaction, as [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes) defines. A change that now passes is decrypted and folded (steps 2 to 5 above) as if it had just arrived. A change that still fails stays rejected. The core may skip changes that can never pass, such as a bad signature or a payload that does not decrypt under a key the member holds.

**Un-folding.** A later control change can make a check fail that a change has already passed, for example a removal whose cutoff lies below changes the member already folded. RFC 0008 lists every way this happens ([What a new change can change](0008-membership.md#what-a-new-change-can-change)). A sealed change then moves from folded to rejected in the transaction that appends the control change, and the fold refolds every field the change touched from the operations of the changes still folded. A field's state is a function of its set of operations (RFC 0004), so the view then equals the view of a member that never folded the change. A bookkeeping table from object and field to the operations that touched them, rebuildable from the log, makes this a lookup instead of a scan. Only sealed changes are un-folded. A control change that loses its verdict is recomputed through `resolve`, and its effects follow at once. The one effect that cannot be undone, destroying a person key, belongs to a shred, which never loses its verdict once accepted ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)).

**A change the relay refuses after the member folded it.** It stays folded, as [RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it) defines. The member records the relay's refusal on the log entry, and the SDK reports it to the app. The view changes only if the member's own check, run again with the control changes it holds, now rejects the change; then it is un-folded as above.

**Why the end state depends only on the set.** A change is folded exactly when it passes its checks against the control state computed from all control changes the member holds. Re-checking and un-folding keep that true after every control change, whatever the order of arrival. Two members that hold the same set of changes therefore hold the same control state, fold the same set of changes, and, by RFC 0004, reach the same view (principle 2). The convergence harness (NOC-9) checks this with control changes in the generated sets, delivered in any order.

### Many changes

When the relay, or another member directly, hands over a page of changes, the core folds the page in one transaction, which is much faster in SQLite than one transaction per change. The page is atomic as a whole: after a crash, either all of it or none of it is in the log and the view, and the relay position in `meta` moves with it. A change that stops at step 2 does not fail the page; it is kept as rejected or parked, as above.

A large first sync is cut into pages of a bounded number of changes, so that readers are never blocked for long ([One writer, many readers](#one-writer-many-readers)). For a member that joins a space, that holds only because it reads the space's control changes first ([A space being joined](#a-space-being-joined)).

### A space being joined

A member joins a space when the relay names it in `welcome` or `added` and the copy holds no space key for it. The member's key envelope was written right after its add, so it sits at the head of the log, after the whole history. Pulled in position order alone, every sealed change before it would fail step 5 and wait as rejected with "no key", and the envelope's arrival would then free the whole backlog in one re-check, in one transaction ([Control changes and changes that wait for them](#control-changes-and-changes-that-wait-for-them)).

So before its first pull of the space, the SDK reads every control change of the space through the relay's `keys` request ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)). It folds each answer like a page of a pull, in one transaction, through the same steps and the same checks, and the cursor stays at 0. Once the copy holds the genesis, the genesis or add that makes the envelope's author a member, and the envelope itself, it walks the key chain and opens the genesis's `model.id`, and the space **opens**. The pull then starts at 0 and brings these control changes again as duplicates, which the member recognises by their ids, and every sealed change passes step 5 as its page arrives. The view grows page by page, and readers read between pages, as for any member that is behind.

**What an app sees while it joins.** Until the space opens, the copy holds no model of it: the genesis carries its `model.id` sealed, so it can be read only with a space key ([RFC 0008, "What it names"](0008-membership.md#what-it-names)). `db.spaces.list()` and `db.spaces.subscribe()` list the space and report it as joining, and `db.spaces.get` answers `notFound` for it until it opens ([RFC 0009, "Spaces"](0009-sdk-api.md#spaces)). With an answer to `keys`, this lasts as long as that request and its fold; without one, with no relay or with an older relay whose `keys` answer holds only the envelopes and the chain, it lasts until the pull reaches the envelope. Once the space opens, its content is partial until the pull reaches the head: `space.status()` reports `initialSyncComplete: false` and how far it is `behind` ([RFC 0009, "Sync and status"](0009-sdk-api.md#sync-and-status)), and queries return what has been folded so far, in their declared order.

**Why the early fold converges.** A change folded early passed its checks against the control changes the member held then. With every control change of the space, the member holds the whole causal past of each one, so the membership state it opens the space with is the one the pull ends in, the member's own role included. A control change the relay left out of `keys`, or appended after it, comes with the pull and un-folds what it rejects, as [Control changes and changes that wait for them](#control-changes-and-changes-that-wait-for-them) says. The end state depends only on the set of changes ([Why the order of arrival does not matter](#why-the-order-of-arrival-does-not-matter)).

**What it does not do.**

- It does not make the first sync shorter as a whole. Every change is still folded once; the work is spread over the pages instead of done at the end, which only spares the second scan of the backlog.
- It does not help where an envelope reaches a member after a backlog of changes under its generation for another reason than a join, such as an envelope written late after a rotation, or a re-grant, nor a join without an answer to `keys`. The re-check then still folds that backlog in one transaction, as [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes) requires: in the browser a read waits for the whole of it, not for one page, and on every target the app's own writes wait for it. Folding such a backlog in bounded batches is NOC-642.

### Why the order of arrival does not matter

The fold applies changes in the order they arrive, which differs between members. That is safe because every field type's state is a function of the set of operations it has received (RFC 0004), and step 4 computes derived values from the folded rows, not from the order in which they were folded. The convergence harness (NOC-9) checks this for the fold as a whole: folding a set of changes in any order, with duplicates, gives byte-identical `c_*` and `fs_*` tables, and the same result as a [rebuild](#rebuilding-the-view) from the log.

### The member's own writes

A write by the app becomes a change: the core encrypts and signs it, then appends and folds it like any other change, in one transaction, before it is sent anywhere (RFC 0002: "It is in the member's view before it leaves the device"). The app reads its own write from the view at once, and keeps working without a relay (island mode).

### One writer, many readers

The fold is the only writer. Natively, the database runs in WAL mode: the fold writes on one connection, readers use their own connections and read the last committed state without waiting for the writer. In the browser, the database has one connection inside a dedicated worker ([SQLite on each target](#sqlite-on-each-target)); reads and folds take turns on it, and the fold commits page by page so a read waits at most for one page.

## Rebuilding the view

The view is computed from the log. Everything in it can be computed again from the frames in `log`, and the core does so when the view no longer matches what the code and the model expect.

### When

On open, the core first checks the member's lock against the newest lock stored in `meta` ([RFC 0005, "Two checks: at build and on the device"](0005-schema-and-model-lock.md#two-checks-at-build-and-on-the-device)). A lock the check refuses opens nothing, and nothing is written. Then the core compares `meta` with what it is running:

| Mismatch                                                                                | What the core does                                                                                             |
| --------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| The model adds a declared index                                                         | `CREATE INDEX` on the existing table. No refold.                                                               |
| The model adds a field or a collection (an additive change, RFC 0005)                   | Add the column or table, and fold the parked operations that are now known (RFC 0002). No full rebuild.        |
| The view format version changed (a new core lays out the view differently)              | Full rebuild.                                                                                                  |
| A field's rule version changed in `model.lock.json` (RFC 0004, RFC 0005)                 | Refold that field in every object of the collection from the log. A different merge rule is always a new rule version, never a new build of the same one: a merge rule never changes under the same type id and rule version (RFC 0004), so two members on different builds of a field type cannot fold differently. |
| `PRAGMA integrity_check` fails on a view table, or a view table is missing, while `log` is intact | Full rebuild.                                                                                          |
| `log` itself is damaged or missing                                                      | Not a rebuild: the member restores its log from the relay or directly from another member, from relay position 0, and folds it.       |

Changes the member wrote but the relay has not yet confirmed exist only in this member's log. Losing the log loses them; this is why the log is kept with full durability ([Desktop and mobile](#desktop-and-mobile)).

### How

A full rebuild folds every frame in `log` into new, empty view tables beside the old ones, in pages, each page in its own transaction. Meanwhile the app keeps reading the old view and new changes keep arriving: each new change is folded into the old view and appended to `log`, so the rebuild picks it up too. When the rebuild has reached the end of `log`, one transaction drops the old tables, renames the new ones and updates `meta`. It leaves `log`, `confirmed_accounts`, `shreds_held` and `ad_hoc_copies` alone, which are no part of the view. Readers then see the new view at once and completely, never half of it.

The rebuild folds the frames in local-position order. Any other order would give the same result ([Why the order of arrival does not matter](#why-the-order-of-arrival-does-not-matter)); local-position order is chosen only because it reads the table sequentially.

The rebuild decrypts every frame again, so it needs the space keys. A person key that was shredded ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)) is gone, and the fold treats that person's personal fields as erased, exactly as it did before the rebuild. A rebuild therefore never brings erased data back.

### What a rebuild costs

A rebuild reads and decrypts the member's whole log. Its time grows with the number of changes, not the number of objects. Compaction (a later RFC) bounds it by replacing old history with a signed snapshot. Until compaction exists, the SDK reports a rebuild's progress, and the app keeps reading the old view while it runs. For a model change that is only additive (the common case), there is no full rebuild at all.

## Declared indexes and ordered pages

GENESIS.md, principle 6: "Queries run only through declared indexes. [...] Every index and view keeps its order, so results come sorted and paginated by default."

### Declared indexes

`model.lock.json` declares each index, as RFC 0005 defines. From the declaration this RFC uses the collection, the fields the index orders by with the direction of each, and which leading fields a query must fix with equality. The core turns each one into an SQLite index:

```sql
CREATE INDEX ix_tasks_by_status_priority
  ON c_tasks (status, priority, space_id, object_id);
```

Every index ends with `(space_id, object_id)`. Together they are unique, so the index order is total: no two rows tie, and a page boundary is always exact.

An index declared with `scope: "space"` ([RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes)) puts the space id first instead, `(space_id, status, priority, object_id)` for the index above, and still ends with the object id, so its order is total too. Its equality prefix starts with the space id, which `space.find` fixes, so a query on it reads one space's rows ([RFC 0009, "Queries and indexes"](0009-sdk-api.md#queries-and-indexes)). An index without the option spans every space of the member, as one database per member allows ([Where the view lives](#where-the-view-lives)). The cursor condition, the bound on the first key and the plan check below work on any key order after the equality prefix, so they apply to it unchanged.

No declared index holds a deleted object, so a query never returns one, while reading the object by its id still finds it, to show or restore it ([RFC 0009, "Queries and indexes"](0009-sdk-api.md#queries-and-indexes)). The implementation keeps the rows out, for example through a partial index on the rows whose object is not deleted, and a restore puts them back; how is the implementation's, as the layout of the tables is ([Where the view lives](#where-the-view-lives)).

A reference, `nc.ref` ([RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)), indexes as one column of 32 bytes, an SQLite `BLOB`: the target's space id followed by the object id, each the 16 bytes RFC 0002 defines, as the reference is stored and whatever its state. The state differs from member to member, so the column leaves it out, and every member of the space builds the same index (principle 2; [RFC 0005, "References into another space"](0005-schema-and-model-lock.md#references-into-another-space)). "All orders of customer X" is then one equality lookup. An index on a reference ends with the referencing object's `(space_id, object_id)`, as every index does. An unset reference, and a value that does not fit ([RFC 0004, "The value and its encoding"](0004-merge-rules-basic-types.md#the-value-and-its-encoding)), index as unset (`NULL`). A cursor holds the 32 bytes as it holds any indexed value.

A query is always "the rows of this index, with these values for its equality prefix, after this cursor, at most N". The SDK offers no other query and no raw SQL: with raw SQL an app could run a full table scan, which breaks principle 6, and could read the merge state and the log directly. The core builds the SQL from the model, and it has one shape. For an index on `status` (equality) and `priority` (ascending), the page after a cursor whose last row has priority 3 reads:

```sql
SELECT status, priority, space_id, object_id FROM c_tasks
WHERE status IS ?
  AND priority >= 3                             -- the bound on the first key: SQLite seeks to the cursor
  AND (priority > 3 OR (priority = 3 AND        -- the cursor, key by key
       (space_id > ? OR (space_id = ? AND
        (object_id > ? OR (object_id = ? AND 0))))))
ORDER BY status ASC, priority ASC, space_id ASC, object_id ASC
LIMIT ?;
```

The first page has neither the bound nor the cursor condition. The cursor condition goes key by key through the keys after the equality prefix, then `space_id` and `object_id`, which are ascending. For a key `k` with the cursor's value at `?`, it is one of four conditions, where `rest` is the condition for the next key and `0` (false) follows the last one:

| Key `k` | The cursor's value is set | The cursor's value is unset (`NULL`) |
| --- | --- | --- |
| Ascending | `(k > ? OR (k = ? AND rest))` | `(k IS NOT NULL OR (k IS NULL AND rest))` |
| Descending | `(k < ? OR k IS NULL OR (k = ? AND rest))` | `(k IS NULL AND rest)` |

This follows the order of [The order of values](#the-order-of-values): an unset value sorts first ascending and last descending. On the first key after the equality prefix, the query adds a bound so that SQLite seeks instead of walking the prefix from its start: `k >= ?` when the key is ascending and the cursor's value is set, `k IS NULL` when it is descending and unset, and none otherwise, so a descending first key scans within the equality prefix. The equality prefix is written `k IS ?`, so a lookup can fix a key to unset.

**The check.** When the core opens a view, it runs `EXPLAIN QUERY PLAN` for the two query shapes of every declared index, its first page and a page after a cursor. It accepts a plan when every step that reads the table, a `SEARCH` or a `SCAN`, goes `USING INDEX` or `USING COVERING INDEX` through the declared index. It refuses to open when a step reads the table without it or through another index, or when the plan sorts in a temporary B-tree (`USE TEMP B-TREE`). An index without an equality prefix plans its first page as `SCAN ... USING COVERING INDEX`, which walks the index in order and stops after the page, so a `SCAN` on the declared index is accepted. A test in the implementation does the same for a model that uses every field type. The spike measured the plan of an earlier shape, a row-value comparison `(priority, id) > (?, ?)`: `SEARCH tasks USING COVERING INDEX tasks_by_priority ((priority,id)>(?,?))`. That shape, a row-value comparison for the cursor, gives an empty page after a row with an unset value, because compared with an unset value it is `NULL`, and it cannot page a descending key, because it compares every key in one direction. That is why the cursor condition goes key by key ([the decision log](../../factory/decisions/2026-11-09-NOC-69-a-page-after-a-cursor-is-written-key-by-key.md) records the call). Row values with ascending indexes only, which leaves a cursor on an unset value broken, and row values where they are correct with the key-by-key condition otherwise, which means two code paths, were not taken.

Filters on a field that is not in the index are not offered. An app that needs one declares an index, or a computed field and a view (the later RFC). This is the price of "reads cost only their result" (RFC 0001), and RFC 0001's [What it is not](0001-nocentraldb.md#what-it-is-not) names it.

### Indexes through a reference

An index may name a field of the object a reference names, `reference.field` ([RFC 0005, "Indexes"](0005-schema-and-model-lock.md#indexes); [RFC 0018, "An index through a reference, with fields of the referenced object"](0018-model-api-for-placement.md#r2-an-index-through-a-reference-with-fields-of-the-referenced-object)). The referencing collection's table then holds, for each reference an index reads through, a column of where the reference resolves, the 32 bytes of the space whose copy holds the target and its object id, `NULL` when it does not resolve to ok; and for each through field a column with the target's value. The SQLite index is built on those columns as on any other, with the condition that every reference it reads through resolves, as it leaves deleted objects out, and a query names the same condition. The columns are the view's, never in the log, and are rebuilt with it.

Derive keeps them from both sides. A change to a referencing object fills its row from the target where it resolves, following traces of moves up to 8, as RFC 0004 resolves a reference. A change to an object that may be a target, its fields, its deletion or its move, fills the rows that name it, in its own space and in each space its traces lead back to, found through an index on the reference's column: an edge's end index serves, and the core adds one for any other reference. The core resolves the target once for the rows in the target's space, which hold an in-space reference, and once for the rows of every other space, and writes their values in one statement each. New person keys of a space fill again the rows whose target resolves there, so a value erased by a shred leaves every index it was in, in the same transaction. A rebuild, an added through index and an upgrade fill every row once per target. The values are a function of the rows the member holds, so the order in which referencing objects and targets arrive does not change them.

Such an index differs from member to member: it holds only targets in spaces this member holds. It is member-local information, as a reference's state is ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves)), and nothing shared is derived from it. What it costs is measured in [RFC 0018, "What it costs"](0018-model-api-for-placement.md#what-it-costs).

### The order of values

The order of an index must be the same on every member and every target, or two members show the same page differently. So:

- **Text sorts by its UTF-8 bytes** (SQLite's `BINARY` collation), never by a locale's rules. Locale-aware collation depends on the platform's ICU or OS version, which would fork behaviour by platform (principle 7). An app that wants "Ä" next to "A" declares a computed sort key (the later RFC). Locale-aware collation in the index was not taken, because two members could then order the same page differently.
- **Numbers** sort numerically; integers and floats as SQLite compares them. The canonical encoding of RFC 0002 gives every value one representation, so equal values sort as equal.
- **An unset field** sorts first in ascending order and last in descending order (SQLite's `NULL` order).
- **A day and a point in time sort as numbers,** the days since 1970-01-01 or the milliseconds since 1970-01-01T00:00:00.000Z in an `INTEGER` column, which is time order, before 1970 included ([RFC 0005, "Days and points in time"](0005-schema-and-model-lock.md#days-and-points-in-time)). A value that does not fit sorts as unset.
- **A reference sorts by its 32 bytes** (SQLite's `BLOB` comparison, `memcmp`): first by the target's space id, then by its object id, the same on every target.
- **The same SQLite version on every target** ([SQLite on each target](#sqlite-on-each-target)), so the comparison code itself is the same.

### Ordered pages

A page is at most N rows, in index order, and a cursor that points after its last row. The cursor holds the last row's index key: the values of the indexed fields, the space id and the object id, plus the index's name and the model hash. The next page is the rows whose key comes after the cursor's in the index's order, written key by key as [Declared indexes](#declared-indexes) shows, which is one walk of the index from the cursor, whatever page it is.

- **A page is cheap at any depth.** Unlike `OFFSET`, a keyset cursor does not read the rows before it. `OFFSET` pagination was not taken: page N reads all rows before it, and rows shift when a fold inserts one before the page boundary.
- **Concurrent folds do not break paging.** A row that did not change between two pages is never skipped and never repeated. A row that changed its indexed values between two pages may appear twice or not at all, because it moved across the boundary. The SDK says so in the cursor's documentation; a consistent snapshot over many pages is not offered (it would hold a read transaction open and block the WAL from shrinking).
- **A cursor is local and holds content.** Its key values are plaintext field values. It never leaves the device in the SDK's design, is never logged, and its `Debug` output is redacted ([RFC 0003, "Secret types do not print"](0003-keys-and-cryptography.md#keys-never-reach-logs-errors-or-telemetry)). An app that puts it in a URL makes a copy the core cannot erase.
- **A cursor from another model is refused.** If the model hash in the cursor differs from the view's, the query fails with a plain error and the app starts from the first page.
- **The default page size** is 50, and the maximum is a fixed number the implementation ticket sets, so a single read cannot hold the database for long.

## SQLite on each target

Principle 7: "The same core runs natively and in a web browser. Behaviour never forks by platform." The fold, the SQL text, the pragmas and the queries are one body of Rust code that talks to SQLite through `rusqlite`. Only two things differ by target, both chosen when the database is opened: the **VFS** (how SQLite reaches storage) and the **location** of the file. The spike runs the same function natively and in a browser and gets the same rows and the same query plan.

| Target                         | SQLite                                                                                       | Storage                                                         | Concurrency                                     |
| ------------------------------ | -------------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ----------------------------------------------- |
| Desktop: macOS, Linux, Windows | `rusqlite` with `bundled`: SQLite compiled from source by `libsqlite3-sys`                   | A file in the app's data directory, WAL mode                    | One writer connection, reader connections       |
| Mobile: iOS, Android           | The same, built for the mobile target                                                        | A file in the app's sandbox, WAL mode                           | As desktop                                      |
| Browser: Chromium, Firefox, Safari | `rusqlite` with `ffi-sqlite-wasm-rs`: `sqlite-wasm-rs`, SQLite compiled to `wasm32-unknown-unknown` | The Origin Private File System (OPFS), through the `opfs-sahpool` VFS of `sqlite-wasm-vfs` | One connection, in a dedicated Web Worker |
| Node.js, through the TypeScript SDK | The Rust SDK's core, as a native addon built with napi-rs; the browser's wasm core where no prebuilt binary exists | As desktop: a file in a directory the app names | As desktop |

One SQLite binding and one body of fold code on every target keeps behaviour the same (principle 7), and the spike shows it works. The risk is two young crates in the browser; the fallback is to fork them ([The spike](#the-spike)). The stacks not taken:

| Rejected | Why |
| --- | --- |
| The official SQLite WebAssembly build (`sqlite3.wasm` with its JavaScript API) in the browser | SQLite would live in a second WebAssembly module, driven from JavaScript. The Rust fold would call it through JavaScript for every statement, and the browser would run a different SQLite binding than native: behaviour would fork (principle 7). |
| wa-sqlite in the browser | The same problem: a separate module behind a JavaScript API. Its `OPFSCoopSyncVFS` handles many tabs better than `opfs-sahpool`. Porting its approach to the Rust VFS was weighed in [RFC 0012](0012-multi-tab-browser-storage.md) and not taken: a lock per transaction on `opfs-sahpool` replaces the owning tab without it (2026-11-16, NOC-357). |
| A VFS on IndexedDB | Works on the main thread and in older browsers, but writes each page through an asynchronous store and is much slower. OPFS exists in every browser we target. |
| The `opfs` VFS of the official build | Needs `SharedArrayBuffer`, so every app's site must send COOP and COEP headers, which break many third-party embeds. |
| SQLite on the browser's main thread | OPFS synchronous access handles are not available there (the spike: `NotSupported`), and a long fold would freeze the page. |
| The system's SQLite natively | Its version differs by OS release, so query plans and edge cases would fork by platform. |

### Desktop and mobile

- **Library.** `rusqlite`, pinned to an exact version, with the `bundled` feature, so the SQLite in the binary is the one we tested, compiled from source. The system's SQLite is never used: its version differs between macOS releases, Linux distributions and Android versions, and so would query plans and edge cases.
- **Durability.** WAL mode with `synchronous = FULL`, so a committed transaction survives a power loss. The log holds the member's unconfirmed writes, which exist nowhere else (principle 3: nothing is lost silently). `synchronous = NORMAL` was not taken: faster, but the last commits before a power loss may be lost.
- **iOS.** The file uses the data-protection class "complete until first user authentication", so the core can fold in the background after the device has been unlocked once since boot. The stricter class "complete" would make the file unreadable while the device is locked, and background sync would fail. It is part of how v1 relies on the device ([What the view stores in plaintext](#what-the-view-stores-in-plaintext)).
- **Limits.** The OS may kill the app at any point; the transaction guarantees the database is consistent afterwards. A full disk makes the fold fail; the change stays with the relay or the member that sent it and is folded later, and the SDK reports the error.
- **Node.js.** The TypeScript SDK runs the core as a native addon, built with napi-rs, that wraps the Rust SDK: SQLite on disk as on a desktop, the platform keystore, and native speed, with the same code as the Rust SDK ([RFC 0009, "Open and close"](0009-sdk-api.md#open-and-close)). On a platform without a prebuilt binary, it falls back to the wasm core the browser runs.

### The browser

- **Library.** The same `rusqlite`, with the `ffi-sqlite-wasm-rs` feature. `sqlite-wasm-rs` compiles SQLite's C source to `wasm32-unknown-unknown` with clang and links it into the core's own WebAssembly module, so the core calls SQLite directly, without a round-trip through JavaScript. `sqlite-wasm-vfs` provides the `opfs-sahpool` VFS, a port of the official SQLite build's VFS of the same name.
- **Where it runs.** In a dedicated Web Worker. `opfs-sahpool` uses OPFS synchronous access handles, which browsers offer only in dedicated workers. On the main thread it fails (the spike: `NotSupported`). The SDK starts the worker; the app talks to it through the SDK's asynchronous API, which is the same API it uses natively.
- **Browser support.** OPFS synchronous access handles exist in Chromium 108+, Firefox 111+ and Safari 16.4+. The spike ran only in Chromium; the view's tests now run in Playwright's Chromium, Firefox and WebKit (NOC-174). The official build's `opfs-sahpool`, which `sqlite-wasm-vfs` ports to Rust, wrote and read back in Playwright's Firefox and WebKit and in branded Safari on iOS and macOS ([NOC-33's findings](../browser-storage.md#findings), measured: Safari (iOS) · SQLite on OPFS (`opfs-sahpool`); measured: Safari (macOS) · SQLite on OPFS (`opfs-sahpool`)); the Rust port has not been checked in branded Safari (see [The spike](#the-spike)).
- **Where a database lives.** Every database of an origin shares one `opfs-sahpool` pool, in the OPFS directory `.opfs-sahpool`. The database named `<name>` is the file `/<name>/nocentraldb.sqlite` in it, as a native database is `nocentraldb.sqlite` in its directory, and its keys sit in IndexedDB under the same name ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)). Each database reserves two slots in the pool, for its file and its rollback journal, as it opens. A name is 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, and is `default` unless the app names another; any other name is refused with `invalidValue`, since it becomes a path on OPFS and the name of an IndexedDB database. An open whose pool another tab holds reaches that tab, as the next point says (NOC-177); before that was built, it failed with `storageFailed` (2026-11-12, NOC-231).
- **No special headers.** `opfs-sahpool` needs no `SharedArrayBuffer`, so the app's site does not need the COOP and COEP headers.
- **One tab owns the database.** A pool of access handles is exclusive: while one tab's worker holds it, another tab of the same origin cannot open it. The SDK elects one tab as the owner with the Web Locks API; the other tabs send their reads and writes to it with a `BroadcastChannel`. When the owner closes, the next tab takes the lock and opens the database. Users open apps in several tabs, and refusing all but one would surprise them. Letting only one tab run the app, while the others show a notice, was not taken. The spike did not cover the owner tab; its own tests run in Chromium, Firefox and WebKit (NOC-177, NOC-344). This is the design of 0.1. [RFC 0012](0012-multi-tab-browser-storage.md) replaces it: every tab opens the database itself and takes it only for one transaction, and no tab owns it (2026-11-16); that design is built after 0.1.
  - The lock and the channel are both named `nocentraldb/<name>`. The owner runs the other tabs' calls through its worker, in order with its own, and passes every event of the core to every tab; a tab's `db.close()` ends only its own connection, and the owner's ends its ownership ([RFC 0009, "Open and close"](0009-sdk-api.md#open-and-close)).
  - A tab whose lock differs from the owner's is refused with `modelRefused`; the owner's relay serves every tab.
  - **The owner gives the database up when its tab is hidden** (`visibilitychange`, `pagehide`), because a phone freezes a hidden tab but leaves it its lock, which would hold every other tab's calls until it wakes (2026-11-15, NOC-333). It answers the calls it already took, tells the other tabs, closes the database and releases the lock; with nothing in flight it does so at once, inside the hide handler. A rich-text binding's write as its page hides is such a call. Because the browser can end the worker together with a page that goes away before that write commits, the binding first puts what the core has not answered into an outbox in `localStorage`, synchronously, and the next open writes it ([RFC 0013, "When the page goes away: the outbox"](0013-rich-text.md#when-the-page-goes-away-the-outbox)). A tab waits for the lock only while it is visible or has calls to send, so the visible tab takes the database over and runs its own writes at once. A call that reaches a tab that no longer owns the database is declined, never run, and goes to the next owner. A hidden tab therefore syncs only while it owns the database: when it is the only tab, it stops syncing until it is shown again or makes a call.
  - **In Safari, a frozen owner can keep the storage.** A browser frees a worker's OPFS handles only some time after the worker ends, and WebKit only once the worker's page runs again. So the owner's worker closes the database and pauses the pool itself, then releases a second Web Lock, `nocentraldb/<name>/worker`, and the next worker waits for that lock before it opens (pm, 2026-11-16, NOC-352). When a phone freezes the owner's tab before it has given the database up, the other tabs' writes wait until that tab runs again. A tab that has waited for the storage for 1 s reports it as `waitingForTab` on `db.durability`, so the app can tell its user ([What the SDK reports](#what-the-sdk-reports); 2026-11-16, NOC-355). A new tab's `nc.open` waits in the same case, without reporting it yet.
  - When the owner goes away, the new owner opens the database with its own options, writes the rich-text outbox's entries of pages that have gone ([RFC 0013](0013-rich-text.md#when-the-page-goes-away-the-outbox)), and every tab reads again what it follows. A call the old owner never answered is sent to the new one, unless it writes and the owner ended without giving the database up, as when its tab crashed: such a write fails with `storageFailed`, saying it may or may not have run, because sending it again could apply it twice. A cursor made before the handover fails with `cursorOfAnotherModel`, as a cursor of a closed database does (pm, 2026-11-13, NOC-177).
- **Size.** The spike's module, SQLite included, is 1.8 MB, or 0.69 MB compressed with gzip.

**Limits of storage in the browser.** These are limits of the platform, and the SDK states them to the developer:

- **The browser can evict the data.** Under storage pressure, a browser may delete an origin's storage unless the site has persistent storage (`navigator.storage.persist()`). Safari deletes all script-writable storage of a site the user has not interacted with for seven days, unless it is a web app added to the home screen. An eviction takes the view, the log and the member key together. The SDK asks for persistent storage on open and reports what is at risk ([What the SDK reports](#what-the-sdk-reports)); [Durability of a browser copy](#durability-of-a-browser-copy) says what each browser does and how the SDK reports it.
- **Private windows.** Firefox and WebKit have no OPFS in a private window. Where OPFS is missing, the SDK does not open the database: `nc.open` fails with `storageUnavailable`, and the app tells its user to use a normal window ([What the SDK reports](#what-the-sdk-reports)). Chromium's private window has OPFS, and drops it after about ten minutes with no database open; the next `nc.open` fails with `storageLost` ([What the SDK reports](#what-the-sdk-reports)).
- **Quota.** The origin's storage quota limits the size of the copy. The SDK reports the quota error instead of failing silently.

### The same fold code on every target

```rust
// The only target-specific code: which VFS and which file.
#[cfg(not(target_arch = "wasm32"))]
fn open(path: &Path) -> rusqlite::Result<Connection> { Connection::open(path) }

#[cfg(target_arch = "wasm32")]
async fn open(name: &str) -> Result<Connection, Error> {
    sqlite_wasm_vfs::sahpool::install::<WasmOsCallback>(&OpfsSAHPoolCfg::default(), false).await?;
    Ok(Connection::open(format!("file:/{name}?vfs=opfs-sahpool"))?)
}

// Everything else, the fold included, takes a &Connection and is the same on every target.
pub fn fold_page(conn: &Connection, frames: &[Frame]) -> Result<Folded, Error> { ... }
```

The browser's one asynchronous step is installing the VFS, once per worker. After that every SQLite call is synchronous inside the worker, as it is on a native thread. The convergence harness and the wasm32 gate (NOC-9, NOC-10) run the same fold tests on both targets.

**The SQLite version must be the same on every target.** The spike found `rusqlite` 0.41.1 with `bundled` builds SQLite 3.54.1, while `sqlite-wasm-rs` 0.6.2 builds SQLite 3.53.4. A difference in SQLite version is a difference in behaviour (query planner, edge cases of comparison), so both are pinned to the same SQLite release: `sqlite-wasm-rs` 0.6.3 and `libsqlite3-sys` 0.39.1 both build SQLite 3.54.1, and a test compares `sqlite_version()` on both targets (`crates/ncdb-core/tests/sqlite_release.rs`, NOC-174).

## Durability of a browser copy

A browser may delete a member's copy, and with it what only that member holds. NOC-33 measured what each browser does with the copy, in Playwright's builds of Chromium, Firefox and WebKit and by hand in branded browsers, and collected what the vendors document. [How long a browser keeps a web app's copy](../browser-storage.md#findings) holds every finding with its source: measured, documented or unknown. This section says what the findings mean for the design, and how developers and their users learn how reliable a browser copy is.

### What a browser does with the copy

- **Eviction takes the member key too.** A browser evicts all of an origin's data at once (documented, MDN), so the view, the log and the member key in IndexedDB ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)) go together. Safari's seven-day deletion names IndexedDB (documented, WebKit); whether it reaches OPFS is unknown. After an eviction, the browser cannot fetch its spaces again as the same member: the person pairs it again as a new device ([RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)), and the changes the member wrote that the relay has not confirmed are lost. [RFC 0001, "What it is not"](0001-nocentraldb.md#what-it-is-not) says the same.
- **Private windows.** Firefox and WebKit have no OPFS in a private window (`getDirectory()` fails), while IndexedDB works; Chromium has OPFS there and deletes it, and IndexedDB, when the window closes (measured). While the window stays open, Chromium drops its OPFS after about ten minutes without a file operation and keeps IndexedDB: kept after 450 s of quiet, gone after 600 s, IndexedDB still there after 660 s ([NOC-33's findings](../browser-storage.md#findings), measured: Chromium (Playwright) · Private window: OPFS without a file operation (off-the-record context); measured: Chromium (Playwright) · Private window: after eleven minutes without a file operation (off-the-record context)). The SDK's worker touches OPFS once a minute while a database is open (NOC-444), so only a database the app has closed is dropped. Branded Firefox on macOS has no OPFS there either, and what a private window held, the member key included, is gone once the window closes ([NOC-33's findings](../browser-storage.md#findings), measured: Firefox · Private window). Within one open private session, IndexedDB, and the member key in it, survives a reload of the page in Playwright's Chromium, Firefox and WebKit (NOC-58; [NOC-33's findings](../browser-storage.md#findings), measured: Chromium (Playwright) · Private window: survives a reload (off-the-record context); measured: Firefox (Playwright) · Private window: survives a reload (private browsing mode); measured: WebKit (Playwright) · Private window: survives a reload (ephemeral context)); in the branded browsers nobody has checked a reload by hand. What branded Safari, Chrome and Edge do in a private window is unknown.
- **Asking for persistent storage.** Firefox shows a popup, and the answer waits for the user (measured: no answer within 5 s; documented, MDN). Chrome and Edge decide silently by heuristics such as installation (documented); Playwright's Chromium and WebKit denied it (measured). Branded Safari denied it on iOS, in the browser and in a Home Screen app, and granted it to a Dock app on macOS; Firefox on macOS showed its prompt ([NOC-33's findings](../browser-storage.md#findings), measured: Safari (iOS) · `persist()`; measured: Safari (iOS) · `persist()` in a home-screen app; measured: Safari (macOS) · `persist()` in a Dock app; measured: Firefox (macOS) · `persist()`). So installing an app to the iOS Home Screen does not make its copy persistent. Most browser copies therefore start as best effort, and asking on open shows Firefox users a popup at first open.

### What the SDK reports

The SDK reports durability in one namespace, `db.durability`, the same on every target. One object answers the question a developer has: what would this user lose if the browser deleted the copy now; only the core knows which changes the relay has confirmed. Two places, `db.storage.persistent` and `db.sync.pending`, each with its own event, would split one answer in two, and a boolean `db.isPersistent` only would leave apps guessing which changes are unconfirmed; neither was taken. `current()` returns `{ storage, unconfirmed, oldestUnconfirmedAt, atRisk }`, and in TypeScript also `waitingForTab` and `droppedEdits`. `subscribe(listener)` calls the listener whenever one of them changes, at most once per fold or push, and returns a function that stops it. `requestPersistent()` asks the browser for persistent storage and resolves when the browser answers, with its answer, `Promise<boolean>`; the new storage is also reported through `subscribe` (2026-11-14, NOC-317). The values:

- `storage: "persistent"`: a native app, or a browser whose `navigator.storage.persisted()` is true. It does not promise that the copy survives the user clearing site data, a lost device, or Safari's seven-day deletion, which persistent storage may or may not stop (unknown).
- `storage: "best-effort"`: the copy is on OPFS and the browser has not granted persistent storage. The browser may delete it when storage runs low, and Safari after seven days without interaction. A Chromium private window reports `best-effort`, because the SDK cannot tell it from a normal window; its copy is deleted when the window closes (measured).
- `storage: "temporary"`: the database was opened in memory, as the Rust SDK's `in_memory()` and Node.js's `inMemory` do for tests, and is gone when it closes. A browser never reports it: where OPFS is missing, the database does not open.
- `unconfirmed`: the number of changes this member wrote that have no relay position yet ([RFC 0007, "Island mode"](0007-relay.md#island-mode)). They exist only on this device. Changes received directly from another member are not counted: their author holds them. `oldestUnconfirmedAt` is the local time of the oldest of them, which the log keeps as `written_at` ([RFC 0002, "On a member"](0002-change-and-log-format.md#on-a-member)), or `null` (2026-11-12, NOC-231); in TypeScript it is a number, milliseconds since the epoch, as the space status gives ages in milliseconds (2026-11-14, NOC-317).
- `atRisk`: true while `unconfirmed` is above zero and `storage` is not `persistent`.
- `waitingForTab` (TypeScript only): true while this browser tab waits for the database's storage, which another tab of the app still holds, and the wait has lasted 1 s. It happens in Safari, behind a tab that was hidden and frozen right after it gave the database up, before it gave the storage back ([The browser](#the-browser); NOC-352). This tab's calls, writes included, wait; none fails. It turns false once the other tab runs again and gives the storage back, and the waiting calls then run. It is true while this tab waits, also before a write is pending, so an app can tell the user before they type. A waiting write is not counted in `unconfirmed`: it is not written yet, and it is lost if the user closes the tab before it runs. Outside a browser it is always false (2026-11-16, NOC-355). Three forms were not taken. Reporting at once would show it for a few milliseconds in a normal handover, while the old tab's worker is still stopping (measured in Firefox), and every app would need its own delay. A field on `db.sync` would mix it with the relay connection, which it is not about. A report of its own, `db.tabs`, would be a new namespace for one boolean. A tab whose own `nc.open` runs while the owner is frozen waits in `nc.open`, before there is a `db` to report on (NOC-356).
- `droppedEdits` (TypeScript only): the rich-text edits from the outbox in `localStorage` that this tab could not write and deleted since `nc.open`, each `{ space, collection, id, field, reason, code }` with no content, where `reason` is `clientIdTaken`, `refused` (with the error's `code`) or `unreadable` ([RFC 0013, "When the page goes away: the outbox"](0013-rich-text.md#when-the-page-goes-away-the-outbox)). An edit that waits in the outbox is not counted in `unconfirmed`: it is no change yet.

The SDK reads `persisted()` on open, after `requestPersistent()`, and whenever the page becomes visible again, because a user can grant or revoke it in the browser's settings.

The SDK asks for persistent storage on open, without waiting: `nc.open` resolves before the browser answers, and `subscribe` reports the answer. In the browser the core runs in a dedicated worker, where browsers offer `persisted()` but not `persist()`, so the page side of the SDK asks with `persist()` and tells the worker, and the worker reads `persisted()` itself (2026-11-12, NOC-231). Eviction loses the member's unconfirmed writes, and the developer must learn that from the SDK, not from a user; leaving it to the app was not taken. An app that wants to explain first opens with `nc.open({ model, persistentStorage: "on-request" })` and calls `requestPersistent()` after its own onboarding text. Two other forms were not taken: `nc.open` waiting for the answer, which leaves it hanging in Firefox until the user answers the popup; and asking only when the app calls `requestPersistent()`, which leaves every app that forgets the call with a best-effort copy.

Where OPFS is missing, as in a private window of Firefox or WebKit, `nc.open` fails with `storageUnavailable`, before it creates a key, and the app tells its user that it does not work in a private window (2026-11-16, NOC-347). The point of a private window is to store nothing, and the point of a local-first app is to store. A copy on SQLite's in-memory VFS, reported as `temporary`, was not taken. It would live only in the memory of the tab that owns the database: when that tab closed, or was hidden and another tab took the database over, the next owner opened an empty copy. The changes the relay had not confirmed were lost, and `unconfirmed` read 0 afterwards, so nothing told the app (measured in WebKit and Firefox, NOC-347). Keeping the database with a hidden owner would have saved it only across tab switches, and a field that reports the loss after a handover would have reported a loss instead of preventing it. A VFS on IndexedDB for the length of the private session was not taken either: it would add a second, much slower storage path to build and test in three engines, with a durability no spike has checked. Chromium's private window is not refused: it has OPFS, the SDK cannot tell it from a normal window, and its copy outlives the owning tab until the window closes.

Where the browser dropped a database's files and kept IndexedDB, as Chromium does with a private window's OPFS after about ten minutes with no database open, `nc.open` fails with `storageLost`, before the worker starts (NOC-445). The SDK records each database it opens twice: a key in the IndexedDB database `nocentraldb-opened`, outside OPFS, and an empty twin file on OPFS. An open that finds the record without its twin refuses, and keeps refusing, until the app opens with `ifStorageLost: "open-empty"`; the default is `"refuse"`. The database then starts empty under the member key IndexedDB kept, so the browser is still the same member, and with a relay it fetches again what the relay holds; the changes the relay had not confirmed are lost. The SDK cannot tell a private window from a normal one, so it records in every browser. Where a browser deletes the origin's data as a whole, at eviction or when the user clears it, the record goes with the files and the key, and the next open is a first one, as today. A record that cannot be read or written leaves the open as it was, and a later loss of that database would go unreported. Three other forms were not taken. Documenting the drop only would leave the loss silent for the app, against "Nothing is lost silently" (GENESIS.md). Opening empty with a flag on `db.durability` would let an app that never reads the flag go on as if nothing happened. Keeping OPFS alive after `close()` with a timer in the page would surprise developers with work that outlives the database, and still lose everything when the tab closes. **For the owner's review (NOC-445):** whether `nc.open` refuses or opens empty with a flag, the names `storageLost` and `ifStorageLost`, and how the app acknowledges the loss.

### What developers and their users read

- **The developer page.** [Browser apps and durability](../browser-durability.md) states NOC-33's findings in plain words per browser: what is lost when, how to reduce the risk (keep syncing, ask for persistent storage, install the app, offer a native app), private windows, the SDK's report and the text for users. Every row names the finding it rests on, and the gate (`scripts/browser-durability.test.mjs`) fails when a row claims more than its finding. A developer has to know this before choosing a browser app for their users (principle 4), which is before reading an API reference, so the same facts in the SDK's API reference only were not taken.
- **Text for end users.** The page carries short English texts that the developer copies into the app, with the placeholders `{appName}` and `{count}`: one for the onboarding of a browser app, one for unsaved changes (for one change and for more), and one for a private window. The SDK ships no text for users: the app owns its interface and its languages, and exported texts, such as `nc.text.durability.unsaved({ appName, count })`, would be more public API to keep stable and translate. The gate checks that each text names the app, stays under 60 words, and uses no word that promises more than the findings.
- **The warning in development.** The README and RFC 0001 link the page. In development, the SDK logs one `console.warn` per page load when `storage` is not `persistent`, so a developer trying a browser app sees the limit on the first day, without reading anything, and the end user's console stays quiet. The same warning in every build, production included, and no warning at all, were not taken. "Development" is `process.env.NODE_ENV !== "production"`, which bundlers replace at build time; where nothing replaces it, the warning stays on. `nc.open({ model, warnings: false })` turns it off. The warning names the status, the number of unconfirmed changes and the page, and nothing else: no content and no ids ("Never write content, keys or personal fields into logs", GENESIS.md). Its text: `NoCentralDB: this browser copy is best-effort. The browser may delete it, together with 3 changes the relay has not confirmed and this browser's member key. See https://github.com/nocentraldb/nocentraldb/blob/main/docs/browser-durability.md`

## What the view stores in plaintext

The log stores ciphertext (RFC 0002). The view does not: it exists so that reads are fast, and a read of an encrypted value would need a decryption per row and could not use an index. So the database on a device holds, in plaintext:

- **Every field's read value** of every object in every space the member belongs to.
- **The merge state** of every field, including the writes that lost (RFC 0004's conflicts). A value someone overwrote is still readable on the device until the field type drops it.
- **The indexes**, which repeat the indexed values.
- **Personal fields**, decrypted, for as long as the person key exists. After a shred (RFC 0003), the fold erases them from the view.
- **Metadata**: space ids, object ids, member ids, relay positions.
- **Leftovers SQLite keeps**: the WAL file, and free pages that still hold deleted rows. With `secure_delete` on, SQLite overwrites deleted content with zeros, and after a shred or after leaving a space the core checkpoints the WAL with `TRUNCATE`. Erasure should remove what the database can reach on a device that comes back online, at a small cost in write speed; SQLite's defaults, where free pages keep old content until reused, were not taken. The limits on flash storage stay, as below.

**Outside the database,** a browser holds one more plaintext: a rich-text edit that waits in the outbox in `localStorage`, from the moment its page hides until its write is answered or, when the page went away first, until the next open of the database in that browser. SQLite's `secure_delete` does not reach it, and neither do shred and erasure ([RFC 0013, "When the page goes away: the outbox"](0013-rich-text.md#when-the-page-goes-away-the-outbox)).

The database holds **no keys**. Private keys live in the platform's keystore, and in the browser as a non-extractable WebCrypto key that wraps the core's keys in IndexedDB ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)).

**What that means for a lost device** (principle 4: say plainly what it does not do):

- **Anyone who can read the device's storage can read every space the member on it belongs to.** NoCentralDB protects the data from the relay, not from someone holding an unlocked device or its disk. Whether a stolen disk is readable depends on the device's own encryption: FileVault, BitLocker, LUKS, and the file-based encryption of iOS and Android protect a device that is off or locked. A browser's OPFS files lie in the browser profile, protected only by the operating system's disk encryption.
- **Removing the lost device's member does not delete its copy.** It stops the member from receiving or writing new changes ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)). What it already holds, it keeps.
- **Shredding does not reach a lost device.** Its acknowledgement never arrives, and the audit shows that (RFC 0003).
- **Overwriting is not erasing on flash storage.** `secure_delete` overwrites the bytes SQLite can reach. An SSD or a phone's flash memory may keep old copies of a block where SQLite cannot reach them. Only the device's own disk encryption covers those.
- **A process running as the user can read the database.** As RFC 0001 says in [What it is not](0001-nocentraldb.md#what-it-is-not), the device is not a security boundary against the user's own processes, agents included.

**Encryption at rest.** For v1 the view relies on the device: the operating system's disk encryption, the platform keystore for keys, and on iOS the data-protection class "complete until first user authentication". The SDK documents what that does not cover. A key held on the same unlocked device protects little more than disk encryption does. Encrypting the database file with SQLCipher or SQLite3 Multiple Ciphers, under a key in the platform keystore, was not taken: it costs speed and adds a key the SDK must manage, and it can be a later RFC if a user's review asks for it. Deciding later, after v1, was not taken either. Storing read values encrypted in the view was not taken: an index cannot order ciphertext, and every read would decrypt every row it scans.

## Reads never touch the network

A read is a query against the view on the device. It returns what the view holds now, and never asks the relay or another member for anything, not even when the view is empty or behind:

- **No fetch on a miss.** A read of an object the member has not received yet returns "not found", not a request to the relay. The SDK exposes how far each space's copy is behind (the relay position the member has folded versus the last one it has heard of) and whether the initial sync is complete, so an app can show "syncing" instead of guessing.
- **Separate code paths.** In the core, the module that runs queries has no dependency on the module that talks to the relay. The implementation ticket enforces it in a test: the query module compiles and its tests pass with the sync module replaced by one that fails on every call.
- **The same in the browser.** Reads are served by the worker that owns the database, from SQLite in OPFS. A read sent from another tab to the owning tab is a message between tabs of the same browser, not a network request.
- **Subscriptions** re-run a query after a fold. They react to what arrived; they never cause a network request themselves.

Syncing is the only thing that uses the network, and it writes to the log, never to a read result directly.

## The spike

The ticket asks for a spike that opens SQLite from Rust compiled to `wasm32-unknown-unknown` in a headless browser. It was run on 2026-11-07 and is not merged. Its code is on no branch: it is in the description of the pull request that introduces this RFC (#36), under "Spike code (not merged)".

**Result: works in Chromium**, with `rusqlite` 0.41.1 (`ffi-sqlite-wasm-rs`), `sqlite-wasm-rs` 0.6.2, `sqlite-wasm-vfs` 0.3.0 (`opfs-sahpool`), `wasm-bindgen` 0.2.130 and Rust 1.99.1, in headless Chromium 153 driven by Playwright.

What it did: one Rust function, `fold_and_page`, creates a table and a declared index, writes 1,000 rows in one transaction, reads a page of three rows after a keyset cursor, and reports the query plan and the SQLite version. The same function ran natively (`rusqlite` with `bundled`, in memory) and in the browser (in a dedicated worker, on OPFS).

| Check                                          | Native                                       | Chromium 153, dedicated worker, OPFS          |
| ---------------------------------------------- | -------------------------------------------- | --------------------------------------------- |
| Builds and opens SQLite                        | Yes                                          | Yes                                           |
| Same page after the cursor                     | `t0790:10, t0469:11, t0148:12`               | `t0790:10, t0469:11, t0148:12`                |
| Query plan                                     | `SEARCH ... USING COVERING INDEX`            | `SEARCH ... USING COVERING INDEX`             |
| Data survives closing and reopening the page   | n/a (in memory)                              | Yes: the second page load found 1,000 rows    |
| SQLite version                                 | 3.54.1                                       | 3.53.4                                        |
| On the main thread instead of a worker         | n/a                                          | Fails: `NotSupported`                         |
| Size of the WebAssembly module                 | n/a                                          | 1.8 MB, 0.69 MB with gzip                     |

What it did not show, and what has been shown since:

- **Firefox and Safari.** Only Chromium was available to the spike. Both browsers support the API `opfs-sahpool` needs, and the official build's `opfs-sahpool` works in both ([NOC-33's findings](../browser-storage.md#findings)), but the Rust spike has not run in them. The view's tests now run in Playwright's Firefox and WebKit too (NOC-174); branded Safari is still unchecked for the Rust port.
- **More than one tab** ([The browser](#the-browser)). The owning tab's tests run in all three engines (NOC-344).
- **Speed** at the size of a real space. The spike measured nothing.
- **The library's maturity.** `sqlite-wasm-rs` and `sqlite-wasm-vfs` are young crates with one main maintainer. They are small and wrap the official SQLite source and a port of its official VFS, so forking them is feasible if they stop being maintained.

## Agreement with GENESIS.md and RFC 0001

| Promise                                                                                     | How this RFC keeps it                                                                                                                         |
| ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| "A full copy per member [...] folds it locally into an SQLite view." (GENESIS.md, RFC 0001) | The fold, one database per member.                                                                                                             |
| "Reads never leave the device." / "Never put the network on the read path."                 | [Reads never touch the network](#reads-never-touch-the-network): no fetch on a miss, and the query module cannot reach the sync module.       |
| Principle 2: every copy converges, computed fields included.                                | The fold applies field types whose state is a function of the set; derived values are computed in the same transaction; the harness checks that an incremental fold equals a rebuild. |
| Principle 3: nothing is lost silently.                                                      | Parked changes and operations stay in the log and are folded after an upgrade; losers stay in the merge state; full durability for the log.    |
| Principle 4: say plainly what it does not do.                                               | [What the view stores in plaintext](#what-the-view-stores-in-plaintext), the browser's storage limits, and what the spike did not show.        |
| Principle 6: queries run only through declared indexes; results sorted and paginated.        | No raw SQL; a plan check on open; keyset cursors with a total order.                                                                           |
| Principle 7: the same core natively and in the browser; behaviour never forks.              | One `rusqlite` binding and one fold; only the VFS and the file location differ; the SQLite version must match.                                 |
| "Never write content, keys or personal fields into logs [...]."                             | Plaintext exists only in memory and in the view; notifications carry ids; cursors are redacted.                                                |
| "Runs on any device [...] web apps in a browser (Chromium-based, Firefox, and Safari)."      | The design uses only APIs those browsers offer. The Rust spike ran in Chromium only; the official build's `opfs-sahpool` works in Firefox and Safari ([Durability of a browser copy](#durability-of-a-browser-copy)). The Rust port in Firefox and Safari is an open check, not a claim. |

One point a reader could take further than the design delivers: RFC 0001 says that "a phone can store a team's complete working set". In a browser, the copy can be evicted (Safari's seven-day rule above), so the "full copy" in a browser is a copy the browser may delete, unlike on a native device. This RFC states that limit, and that the member key goes with the copy; RFC 0001's [What it is not](0001-nocentraldb.md#what-it-is-not) says the same.

## How this RFC relates to the others

It builds on [RFC 0001](0001-nocentraldb.md), which promises that every member "folds [the log] locally into an SQLite view" and that "reads never leave the device". [RFC 0002](0002-change-and-log-format.md) defines the log and keeps it in the same SQLite database as the view. [RFC 0003](0003-keys-and-cryptography.md) defines the keys that decrypt a change before it is folded, and [RFC 0008](0008-membership.md) the control changes that decide who may write. [RFC 0004](0004-merge-rules-basic-types.md) defines how a field merges. [RFC 0005](0005-schema-and-model-lock.md) defines the schema and `model.lock.json`, which declares the collections, fields and indexes this RFC turns into tables; where and how the lock declares an index is RFC 0005's to define. This RFC uses those documents only through the properties it names.

## Decisions

- **2026-11-12 · A database lives at a name on OPFS, and the SDK reports its durability.** ([decision](../../factory/decisions/2026-11-12-NOC-175-a-browser-database-opens-at-a-name-on-opfs-and-durability.md))
- **2026-11-12 · The age of a provisional erasure counts from when this device first held the shred.** ([decision](../../factory/decisions/2026-11-12-NOC-234-a-decision-on-a-later-shred-of-a-taken-back-key-changes-nothing.md))
- **2026-11-13 · One tab owns a browser database, and the other tabs reach it.** ([decision](../../factory/decisions/2026-11-13-NOC-177-a-tab-with-another-lock-is-refused-and-the-owners-relay-serves-every-tab.md); [decision](../../factory/decisions/2026-11-13-NOC-177-a-write-the-lost-owner-tab-never-answered-fails-and-is-not-sent-again.md))
- **2026-11-14 · `requestPersistent()` answers the browser's answer.** ([decision](../../factory/decisions/2026-11-14-NOC-317-request-persistent-answers-the-browsers-answer.md))
- **2026-11-15 · A hidden owner tab gives the database up.** ([decision](../../factory/decisions/2026-11-15-NOC-333-a-hidden-owner-tab-gives-the-database-up.md))
- **2026-11-15 · Which object each copy came from is a device-local table, `ad_hoc_copies`.** ([decision](../../factory/decisions/2026-11-15-NOC-320-q5-the-copies-are-a-device-local-table.md))
- **2026-11-16 · The owner's worker gives the storage back itself, and the next worker waits for it.** ([decision](../../factory/decisions/2026-11-16-NOC-352-the-owners-worker-gives-the-storage-back-and-the-next-waits-for-it.md))
- **2026-11-16 · A tab that waits for another tab's storage reports `waitingForTab` after 1 s.** ([decision](../../factory/decisions/2026-11-16-NOC-355-a-tab-that-waits-for-another-tabs-storage-reports-waitingfortab-after-1-s.md))
- **2026-11-16 · A browser window without OPFS refuses to open with `storageUnavailable`.** ([decision](../../factory/decisions/2026-11-16-NOC-347-a-browser-window-without-opfs-refuses-to-open.md))
- **2026-11-16 · RFC 0012 replaces the owning tab: every tab takes the database per transaction, after 0.1.** ([decision](../../factory/decisions/2026-11-16-NOC-357-browser-tabs-take-the-database-per-transaction.md); [decision](../../factory/decisions/2026-11-16-NOC-357-every-browser-tab-opens-the-database-itself-on-the-same-relay.md))
- **2026-11-23 · A browser database whose files the browser dropped is refused with `storageLost`, until the app opens it with `ifStorageLost: "open-empty"`.** ([decision](../../factory/decisions/2026-11-23-NOC-445-a-browser-database-whose-files-were-dropped-is-refused-with-storagelost.md))
- **2026-11-29 · A member that joins a space folds its control changes first, and the app sees the space as joining until it opens.** ([decision](../../factory/decisions/2026-11-29-NOC-637-a-new-member-reads-a-space-s-control-changes-first-and-db-spaces-reports-a-space-being-joined.md))
- **2026-11-29 · A rich-text edit the core has not answered when its page hides waits in an outbox in `localStorage`, which the next open writes.** ([decision](../../factory/decisions/2026-11-29-NOC-651-an-unanswered-rich-text-edit-waits-in-a-plaintext-outbox-in-localstorage-until-the-next-open-writes-it.md))

## History

- 2026-11-10 · First published (RFC 0001 to RFC 0010 rewritten as fresh texts, NOC-165)
- 2026-11-11 · RFC 0009 and RFC 0006 record the space status names and the confirmed_accounts table; RFC 0003 wording (NOC-195, #179)
- 2026-11-11 · RFC 0008 makes a shred final when accepted, and widens the sign-off for one admin account (NOC-229, #220)
- 2026-11-12 · The Rust SDK opens a database at a name on OPFS in the browser (NOC-175, NOC-231, #236)
- 2026-11-12 · The Rust SDK reports provisional erasures and finalizes them after 7 days (NOC-234, #244)
- 2026-11-14 · One tab owns a browser database, and the other tabs reach it (NOC-177, #325)
- 2026-11-15 · db.durability, db.view and nc.open's persistentStorage in the TypeScript SDK (slice 3) (NOC-315, #332)
- 2026-11-15 · A hidden owner tab gives the database up, and the visible tab takes it over (NOC-332, #344)
- 2026-11-16 · A browser window without OPFS refuses nc.open with storageUnavailable (Safari and Firefox private windows) (NOC-347, #376)
- 2026-11-16 · db.durability reports waitingForTab while a tab waits for another tab's storage (Safari, frozen owner) (NOC-355, #380)
- 2026-11-19 · The RFC follows the glossary's terms, says under its status what 0.1 builds, and states no stale fact about the code (NOC-362, #387)
- 2026-11-19 · Decisions and History record the decisions and changes since the RFC's publication (NOC-362, #388)
- 2026-11-19 · The table `ad_hoc_copies`, what a rebuild keeps, and RFC 0012's verdict on `OPFSCoopSyncVFS` (NOC-362, #389)
- 2026-11-20 · A plain introduction to the ideas behind it, and its dependencies moved to the end, content unchanged, at the owner's request (NOC-362, #387)
- 2026-11-21 · A day and a point in time sort as numbers, in time order (NOC-412, #430)
- 2026-11-23 · Its status line and its Decisions entries name nobody who decided; the decision log records it (NOC-454, #449)
- 2026-11-23 · Inline attributions keep the date and the ticket and name nobody who decided; the decision log records it (NOC-481, #475)
- 2026-11-23 · nc.open reports a browser database whose files Chromium dropped in a private window with storageLost (NOC-445)
- 2026-11-29 · Derive keeps the values of an index through a reference, and a row it fills counts as touched (NOC-570)
- 2026-11-29 · A space being joined: the member folds the control changes `keys` returns before its first pull, each page then folds as it arrives, and what an app sees until the space opens (NOC-637, NOC-641)
- 2026-11-29 · A rich-text binding keeps what is unanswered as its page hides in an outbox in `localStorage`; a new owner writes it first (NOC-651, NOC-655, #566)
