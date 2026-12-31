// The database an app opens in the browser (RFC 0009, "Open and close",
// "Write", "Get by id", "Queries and indexes", "Subscribe", "Spaces";
// NOC-176 slices 1 and 2). The SDK runs the core,
// the Rust SDK compiled to WebAssembly, in a dedicated worker it starts
// itself, and speaks to it in the bridge's messages
// (crates/nocentraldb/src/bridge/mod.rs): canonical CBOR, one request and
// one answer at a time. `@nocentraldb/sdk` ships the worker script and the
// wasm module and finds them with `new URL(..., import.meta.url)` (Carsten,
// 2026-11-12, NOC-274).

import type { RecoveryCode } from "./account.ts";
import type { RichTextReading } from "./anchored.ts";
import { connectWorker } from "./connect.ts";
import type { Durability, ViewStatus } from "./durability.ts";
import { SetElements } from "./elements.ts";
import type { LaterEdit } from "./later.ts";
import type { FirstDocument } from "./markdown.ts";
import type { Invitation, Members } from "./members.ts";
import type { NativeCore } from "./native.ts";
import { connectNative } from "./nativeOpen.ts";
import type { Infer, model } from "./nc.ts";
import type { SpaceStatus } from "./status.ts";
import type { SyncStatus } from "./sync.ts";

/** A collection handle of the model, such as `model.tasks`. */
type AnyCollection = Parameters<typeof model>[0][string];

/** An object id or a space id: 16 bytes as 32 lowercase hex digits (RFC 0009, "Get by id"). */
type Id = string;

/** Elements to add to, or remove from, a set or many links: what `nc.add` and `nc.remove` give. */
interface Elements<E> {
  readonly "nc.elements": E;
}

/** What a reference field takes besides `{ space, id }` (RFC 0018, "One function, two cases"): an object the SDK read, of which it takes `$space` and `$id`, or a bare object id, which names the written object's own space. */
type ReferenceForms = { readonly $space: Id; readonly $id: Id } | Id;

/** What a write takes for a field that reads as `T`: the value, `null` to clear it, for a reference also `ReferenceForms`, for an inline file `InlineFileWrite`, or for a set or many links `nc.add` / `nc.remove`. */
type Write<T> = [T] extends [readonly (infer E)[] | undefined]
  ? Elements<E>
  : [T] extends [{ space: Id; id: Id } | undefined]
    ? Exclude<T, undefined> | ReferenceForms | null
    : [T] extends [{ bytes: Uint8Array } | undefined]
      ? InlineFileWrite | null
      : Exclude<T, undefined> | null;

/** What an inline file's field takes: its bytes, and its name and media type, which may be left out (RFC 0009, "Field operations per field type"). */
type InlineFileWrite = { bytes: Uint8Array; name?: string; type?: string };

/** The fields of the collection `C`, as its brand carries them. */
type FieldsOf<C> = C extends { readonly "nc.collection": infer F } ? F : never;

/** The values a create or an update writes, by field name; `undefined` writes nothing. A rich-text field takes a first document, `nc.richText.fromMarkdown`, or an agent's anchored edits, `nc.richText.edit`, whose type is a kind of `FirstDocument` (RFC 0013, "Writing"); any other field `Write` of what it reads as. */
type Values<C> = C extends AnyCollection
  ? {
      [K in keyof Infer<C>]?:
        | ([FieldsOf<C>[K & keyof FieldsOf<C>]] extends [
            { readonly "nc.richText": true },
          ]
            ? FirstDocument
            : Write<Infer<C>[K]>)
        | undefined;
    }
  : never;

/** An object as `space.get` reads it (RFC 0009, "Get by id"). */
type Read<C> = C extends AnyCollection
  ? Infer<C> & {
      readonly $id: Id;
      readonly $space: Id;
      readonly $deleted: boolean;
      /** On a trace, which the old space keeps of an object moved out of it: the space it moved to; a trace shows no fields (RFC 0016, "The SDK call and its notice"; Carsten, 2026-11-29, NOC-645). */
      readonly $moved?: { readonly space: Id };
    }
  : never;

/** Where the page after another starts. It holds the page's last position on this device and prints as `[redacted]`; another database refuses it with `cursorOfAnotherModel` (RFC 0009, "Queries and indexes"). */
interface Cursor {
  toString(): string;
}

/**
 * A query of a declared index, whose objects are `T`: the handle
 * `model.<collection>.indexes.<index>`, with `.where` fixing its `where`
 * fields (`E`, their values in index order), `.take` the page size (50 by
 * default, at most 1000) and `.after` where the page starts (RFC 0009,
 * "Queries and indexes"; RFC 0018, "Named equality and order in an index"). Each returns a new query.
 */
export interface Query<T, E extends readonly unknown[] = readonly []> {
  /** Fixes the index's `where` fields, one value each, in their order. */
  where(...values: E): Query<T>;
  /** The same call as `where`, for an index declared with `equal`. */
  equal(...values: E): Query<T>;
  /** Sets the page size: 50 by default, at most 1000. */
  take(n: number): Query<T, E>;
  /** Starts after the cursor of an earlier page. */
  after(cursor: Cursor): Query<T, E>;
  /** Brands the query with its objects' type. */
  readonly "nc.query"?: T;
}

/** One page of a query: its objects in index order, the cursor after the last one when more may follow, and whether more do. */
export interface Page<T> {
  readonly items: T[];
  readonly cursor: Cursor | undefined;
  readonly hasMore: boolean;
}

/** Stops a subscription. */
type Stop = () => void;

/** What one fold touched in one collection (RFC 0009, "Subscribe"): ids, never values, and whether the change was this member's own write. */
interface Change {
  readonly space: Id;
  readonly collection: string;
  readonly ids: readonly Id[];
  readonly origin: "local" | "remote";
}

/** What a write answers: its change id and the ids of the objects it created, in order. */
interface Written {
  /** The change's id; for a write split into several changes, the last part's, which depends on every other part. */
  readonly change: string;
  readonly ids: readonly Id[];
}

/** A transaction: the writes one `space.write` records and turns into one change (RFC 0009, "One write, one change"). */
export interface Tx {
  /** Records the creation of an object and returns its new id, drawn on the device. On an edge collection it returns `void`: the core derives the edge's id from its ends, and the id comes back in the write's `ids` (RFC 0018, "Unique per pair"; Carsten, 2026-11-28, NOC-620). */
  create<C extends AnyCollection>(
    collection: C,
    values: Values<C>,
  ): C extends { readonly "nc.edge": true } ? void : Id;
  /** Records a write of `values` to the object `id`. */
  update<C extends AnyCollection>(
    collection: C,
    id: Id,
    values: Values<C>,
  ): void;
  /** Records the deletion of the object `id`. */
  delete(collection: AnyCollection, id: Id): void;
  /** Records the restore of the deleted object `id`. */
  restore(collection: AnyCollection, id: Id): void;
}

/** A space: its objects are read and written through it (RFC 0009, "Spaces"). */
export interface Space {
  /** The space id, 32 lowercase hex digits. */
  readonly id: Id;
  /** The members of this space: add, list, re-role and remove (RFC 0009, "Invitations and members"). */
  readonly members: Members;
  /** In an ad-hoc space this database created: the space and id of the object `copy` was copied from, or `undefined` on any other database; the mapping never syncs (RFC 0009, "Sub-agents and ad-hoc spaces"; Carsten, 2026-11-16, NOC-351). */
  sourceOf(
    copy: Id,
  ): Promise<{ readonly space: Id; readonly id: Id } | undefined>;
  /** In an ad-hoc space this database created: the copy of the object `source` of `sourceSpace`, or `undefined` when this database copied no such object into it. */
  copyOf(sourceSpace: Id, source: Id): Promise<Id | undefined>;
  /** The references of this space that this member reads through the trace of a move, and the write that follows them (RFC 0018, "An end that moves"). */
  readonly references: import("./references.ts").References;
  /** Leaves the space: this member writes its own removal and keeps its copy; the last admin is refused with `lastAdmin` (RFC 0009, "Spaces"). */
  leave(): Promise<{ readonly notice: import("./members.ts").Notice }>;
  /** The audit of this space's erasures; every member may read it, a reader too (RFC 0009, "Erasures"). */
  readonly erasures: {
    /** Each erasure, with who deleted the person key, who only saw it and who never answered. */
    list(): Promise<ErasureEntry[]>;
    /** Takes the provisional erasure `shred` back within its 7 days, and gives `takenBack`: only an admin of the performer's account may, others are refused with `notAllowed`; a shred that is final, decided or not of this space is refused with `invalidValue` (RFC 0009, "Erasing a person"; Carsten, 2026-11-15, NOC-326). */
    takeBack(shred: string): Promise<import("./members.ts").Notice>;
  };
  /**
   * The causal version of the objects with these ids in this space (RFC 0009, "The causal version of objects"): of the changes this copy folded that write one of them, those that no other of them happened after. A change writes an object when it creates, updates, deletes or restores it, or holds any operation on one of its fields. An id this copy holds no change of adds nothing, so objects with no change give the empty version.
   * It covers the objects named, not those they link or reference, and only the changes this copy holds and can read; a change the copy holds but cannot read yet, parked because it needs a newer SDK or rejected while it waits for its key, counts like one it has not received, so the same read changes give the same text on every member, and an app compares versions with `compare`, not by their text. Each call walks the space's log.
   */
  version(ids: readonly Id[]): Promise<import("./causal.ts").Version>;
  /**
   * How version `a` stands to version `b`, from the changes this copy holds: `"before"` when `b` holds changes `a` misses, `"after"` the other way round, `"equal"` when both name the same changes, `"concurrent"` when each misses changes of the other, and `"unknown"` when this copy does not hold a change one of them names, or the walk between them needs a dependency it does not hold, or holds but cannot read yet; after sync, an upgrade or the key, the same call may answer. Two members that hold and can read the same changes answer the same.
   * A version of another space, or a text that is no version, is refused with `invalidValue`.
   */
  compare(
    a: import("./causal.ts").Version,
    b: import("./causal.ts").Version,
  ): Promise<"before" | "after" | "equal" | "concurrent" | "unknown">;
  /** The stored files of this space (RFC 0009, "Files"). */
  readonly files: import("./files.ts").SpaceFiles;
  /** What this space holds that a read does not show, as a report (RFC 0009, "Sync and status"). */
  readonly status: {
    /** The report as it is now. */
    current(): SpaceStatus;
    /** Calls `listener` with the report at once, and again whenever it changes. A provisional erasure's age growing with the clock is not a change by itself: the report passed carries the age as of then, and `current()` gives it as of now. */
    subscribe(listener: (status: SpaceStatus) => void): Stop;
  };
  /**
   * Moves `objects`, read from this space, to `destination`, keeping their ids: the destination gets each object with the values this copy reads now, then this space keeps a trace of it, which reads `$moved: { space }` beside `$id`, `$space` and `$deleted` and shows no fields (RFC 0016, "What a move is").
   * `objects` takes objects this database read, as `space.get`, `find` and `subscribe` give them; any other object, a spread of one too, is refused with `invalidValue`.
   * A link to an object left behind is cleared and counted. Refused, with nothing written: an object of another space or one already moved (`invalidValue`); a member that may not write in either space (`notAllowed`, `notMember`); a destination of another model (`spaceOfAnotherModel`); and, for now, an object that holds a personal value or a set plugin field (`notAllowed`).
   * Gives the notice `objectMoved`, the ids in the new space in the order given, an edge whose ends the move writes with the new space under the id they derive there (RFC 0018, "An end that moves"), the number of cleared links, and each field that held a conflict, which the move resolved to the winning value, as `{ id, field }`.
   */
  move(
    objects: readonly object[],
    destination: Space,
  ): Promise<{
    readonly notice: import("./members.ts").Notice;
    readonly ids: readonly Id[];
    readonly clearedLinks: number;
    readonly conflicts: readonly { readonly id: Id; readonly field: string }[];
  }>;
  /** What moved out of this space, read from its log each time the app asks (RFC 0016, "Later edits", "Two moves at once"). */
  readonly moves: {
    /** Each object moved out of this space that has later edits, with the space it moved to and its edits in clock order; every member of this space reads the same, after a reopen too. */
    laterEdits(): Promise<
      {
        readonly id: Id;
        readonly space: Id;
        readonly edits: readonly LaterEdit[];
      }[]
    >;
    /** Writes `edits`, later edits of this space, into the space their objects moved to, as one write, each as this space holds it: `edits` names them only. Refused, with nothing written: an edit that is no later edit of this space, or edits of objects moved to different spaces (`invalidValue`); an edit of kind `"other"` (`notAllowed`). */
    carryOver(edits: readonly LaterEdit[]): Promise<Written>;
    /** Each object of this space that two moves sent to two spaces at once: the space the move that won names, where its trace leads, and the spaces the lost moves name, each of which may hold a live copy. */
    conflicts(): Promise<
      {
        readonly id: Id;
        readonly space: Id;
        readonly lost: readonly Id[];
      }[]
    >;
  };
  /**
   * Records the writes of `record` and turns them into one change of this space.
   *
   * A write whose change would exceed the relay's limit of 16 MiB is split, between objects, into several changes, each within the limit (NOC-431). On this device it stays atomic: every part is folded in one transaction. **On other devices it is not atomic**: the parts arrive and fold one by one, so another member can see part of the write before the rest arrives, and a part the relay refuses leaves the others standing. One operation, or the operations of one object, that do not fit into one change are refused with `tooLarge`, before anything is written. A write well below the limit, such as a few hundred objects, is always one change.
   */
  write(record: (tx: Tx) => void): Promise<Written>;
  /**
   * Opens a binding on the rich-text field `field` of the object `id`: a `Y.Doc` the SDK keeps in step with the field, which an editor edits (RFC 0013, "An editor: the binding"). It writes the editor's edits as one change at each pause in typing, reports in `status` whether the editor shows the whole field, and gives its client id back on `close`. A core without rich text answers `notSupported`; an object the copy does not hold, `notFound`.
   */
  richText(
    collection: AnyCollection,
    id: Id,
    field: string,
  ): Promise<import("./editor.ts").RichTextBinding>;
  /**
   * Reads the rich-text field `field` of the object `id` as Markdown, with the version an agent's `nc.richText.edit` names (RFC 0013, "An agent: anchored edits"). The database holds the version in memory for 10 minutes from its last use, this read or an edit made with it, and never across an open. A field nothing was written to reads as empty Markdown. A core without rich text answers `notSupported`; a field that is not rich text, `invalidValue`; an object the copy does not hold, `notFound`.
   */
  readRichText(
    collection: AnyCollection,
    id: Id,
    field: string,
  ): Promise<RichTextReading>;
  /** A write with one create. */
  create<C extends AnyCollection>(
    collection: C,
    values: Values<C>,
  ): Promise<Written>;
  /** A write with one update. */
  update<C extends AnyCollection>(
    collection: C,
    id: Id,
    values: Values<C>,
  ): Promise<Written>;
  /** A write with one delete. */
  delete(collection: AnyCollection, id: Id): Promise<Written>;
  /** A write with one restore. */
  restore(collection: AnyCollection, id: Id): Promise<Written>;
  /** The object `id` of `collection`, deleted or not, or `undefined` when the copy holds none. */
  get<C extends AnyCollection>(
    collection: C,
    id: Id,
  ): Promise<Read<C> | undefined>;
  /** A page of a query of an index with `scope: "space"`, in this space. */
  find<T>(query: Query<T, readonly unknown[]>): Promise<Page<T>>;
  /** Follows a query in this space: its page at once, and again after every fold in this space that touched its collection. */
  subscribe<T>(
    query: Query<T, readonly unknown[]>,
    listener: (page: Page<T>) => void,
  ): Stop;
  /** Follows the object `id` of `collection`: as `get` reads it, at once and after every fold in this space that touched the collection. */
  subscribe<C extends AnyCollection>(
    collection: C,
    id: Id,
    listener: (object: Read<C> | undefined) => void,
  ): Stop;
}

/** One erasure of a space, as `space.erasures.list()` gives it (RFC 0009, "Erasures"; Carsten, 2026-11-12, NOC-246). */
interface ErasureEntry {
  /** The change id of the erasure's shred entry. */
  readonly shred: string;
  /** `"final"` for a shred, or a provisional one a decision finalized; `"provisional"` until a decision ends it; `"takenBack"` when its account took it back; `"waiting"` while this copy lacks part of the shred's causal past, with no members until the gap fills (Carsten, 2026-11-20, NOC-392). */
  readonly state: "final" | "provisional" | "takenBack" | "waiting";
  /** The member that performed it, and its account's fingerprint. */
  readonly performer: { readonly id: string; readonly account: string };
  /** The fingerprint of the account that signed it off. */
  readonly signOff: string;
  /** Every member that could have held the person key; none while the erasure is waiting. */
  readonly members: readonly {
    readonly id: string;
    readonly account: string;
    /** Whether it is still a member. */
    readonly current: boolean;
    /** Whether it confirmed it deleted the key, only saw the shred, or never answered. */
    readonly acknowledged: "deleted" | "seen" | "missing";
  }[];
}

/** A space as `db.spaces.list` gives it. */
interface SpaceEntry {
  readonly id: Id;
  readonly role: string | null;
  /** Whether this member is still joining the space; `db.spaces.get` is `notFound` for it until it opens (RFC 0009, "Spaces"). */
  readonly joining: boolean;
  /** Whether the space is of this database's model, or of another (RFC 0009, "Spaces of another model"); `null` while it is joining. */
  readonly model: "ours" | "another" | null;
}

/** This member's database (RFC 0009, "Open and close"). */
export interface Db {
  readonly spaces: {
    /** Creates a space, offline if need be; this member is its first admin. */
    create(): Promise<Space>;
    /** The space `id`; `notFound` when the copy holds none. */
    get(id: Id): Promise<Space>;
    /** Every space of this member, with its role, a space it is still joining too. */
    list(): Promise<SpaceEntry[]>;
    /** Calls `listener` with the list, then with each new list when a space is added, starts joining or opens, is left or removed, or its role changes (RFC 0009, "Spaces"). A change the database took before a call reaches `listener` before that call answers; a change it takes while the call runs may already be in the answer, and reaches `listener` right after it. If the core could not start following the list, as when its storage failed, `listener` hears nothing until the next `subscribe`, which asks again. */
    subscribe(listener: (spaces: SpaceEntry[]) => void): Stop;
    /**
     * Creates an ad-hoc space for a sub-agent: a space with a fresh key, which syncs as any other, holding a copy of each object of `copy` as a new object with a fresh id (RFC 0009, "Sub-agents and ad-hoc spaces"; Carsten, 2026-11-16, NOC-351).
     * `copy` takes objects this database read, as `space.get`, `find` and `subscribe` give them; any other object, a spread of one too, is refused with `invalidValue`.
     * A copied link points to the copy of its target, or is cleared; personal and plugin fields are not copied. `personal` and `local` are refused with `notAllowed` for now.
     * Gives the space, its `adHocSpaceCreated` notice, each source with its copy in the order of `copy`, and how many links were cleared and plugin fields not copied.
     */
    createAdHoc(options: {
      copy: readonly object[];
      personal?: boolean;
      local?: boolean;
    }): Promise<{
      readonly space: Space;
      readonly notice: import("./members.ts").Notice;
      readonly copies: readonly { readonly source: Id; readonly copy: Id }[];
      readonly clearedLinks: number;
      readonly pluginFieldsNotCopied: number;
    }>;
  };
  /** A page of a query of an index across every space of the member. */
  find<T>(query: Query<T, readonly unknown[]>): Promise<Page<T>>;
  /** Follows a query: its page at once, and again after every fold that touched its collection, whole pages, never diffs (RFC 0009, "Subscribe"). */
  subscribe<T>(
    query: Query<T, readonly unknown[]>,
    listener: (page: Page<T>) => void,
  ): Stop;
  /** The change event: after each fold, its space, collection and the ids it touched, and its origin (RFC 0009, "Subscribe"). */
  readonly changes: {
    /** Calls `listener` after each fold, once per collection it touched. */
    subscribe(listener: (change: Change) => void): Stop;
  };
  /** This member's invitation, with its account's fingerprint and its member id, for an admin to add it to a space (RFC 0009, "Invitations and members"). */
  invitation(): Promise<Invitation>;
  /** This database's own member id, 64 lowercase hex digits: readable as soon as the database is open, before any space holds the member, and the id an admin's `members.list()` shows once it added it. It is public (RFC 0009, "Invitations and members"; Carsten, 2026-11-29, NOC-661). */
  readonly member: string;
  /** The relay connection, as a report (RFC 0009, "Sync and status"). */
  readonly sync: {
    /** The report as it is now. */
    current(): SyncStatus;
    /** Calls `listener` with the report at once, and again whenever it changes. */
    subscribe(listener: (status: SyncStatus) => void): Stop;
    /** Stops syncing, for an app that wants to stay offline; the connection reads `"paused"` until `resume`. */
    pause(): Promise<void>;
    /** Syncs again after `pause`. */
    resume(): Promise<void>;
    /** Whether the relay holds the change `change`, as `write` answered its id. */
    isConfirmed(change: string): Promise<boolean>;
    /** Resolves when the relay holds the change `change`. It may never resolve: the relay can refuse the change, or never be reached. */
    confirmed(change: string): Promise<void>;
  };
  /** The stored files of every space of this database (RFC 0009, "Files"). */
  readonly files: import("./files.ts").DbFiles;
  /** What this copy would lose if the browser deleted it now, as a report (RFC 0006, "What the SDK reports"). */
  readonly durability: {
    /** The report as it is now. */
    current(): Durability;
    /** Calls `listener` with the report at once, and again whenever it changes. */
    subscribe(listener: (durability: Durability) => void): Stop;
    /** Asks the browser for persistent storage and answers its answer; the new storage is also reported through `subscribe`. */
    requestPersistent(): Promise<boolean>;
  };
  /** The view's report: whether a rebuild runs, and how far it is (RFC 0009, "Sync and status"). */
  readonly view: {
    /** The report as it is now. */
    current(): ViewStatus;
    /** Calls `listener` with the report at once, and again whenever it changes. */
    subscribe(listener: (view: ViewStatus) => void): Stop;
  };
  /** This member's account: its recovery code, and whether this open recovered it (RFC 0009, "Accounts and devices"). */
  readonly account: {
    /** The account's identity, its recovery key in hexadecimal: public, the same on every device and agent of the account and after a recovery, and what the app's backend signs an admission for (RFC 0015, "In the SDK"). `null` while the database waits to be paired. */
    readonly identity: string | null;
    /** How this database came to its account: `"created"` where it drew the account, so the app seeds its first data here; `"paired"` after a pairing, so the account's data reaches it through sync; `"recovered"` after `recover`. `null` while the database waits to be paired (RFC 0010, "The account space"; NOC-586). */
    readonly origin: "created" | "paired" | "recovered" | null;
    /** Signs `bytes`, at most 65,536, with the account key under `context`, 1 to 64 printable ASCII characters other than the space such as `"nexflow.it/agent-login"`, and gives the account signature, which `nc.verifyAccountSignature` checks against `identity` (RFC 0009, "Accounts and devices"). A context or bytes outside their limits fail with `invalidValue`; a database that holds no account key, a paired agent's, a sub-agent's or one waiting to be paired, with `notAllowed`. */
    sign(context: string, bytes: Uint8Array): Promise<Uint8Array>;
    /** The recovery code while the person has not confirmed they stored it, else `null`; shown again on every open until then. */
    recoveryCode(): Promise<RecoveryCode | null>;
    /** `accountRecovered` on the open that recovered the account with `recover`, else `null`. */
    recovered(): Promise<import("./members.ts").Notice | null>;
    /** On a device of the account, after a person confirmed the new device: the answer to show it, the spaces the new device was added to, each with its notice, and the spaces whose admins the app asks (RFC 0010). `kind` is `"device"` or `"agent"`. An agent joins the `spaces` named for it, each with its role, before the answer is given, and `added` lists one `agentAdded` notice per space; without `spaces` it joins none. Every space must be one this device holds and administers: a space where it is no admin rejects with `notAllowed`, and a space it does not hold, the account space, or a space named twice with `invalidValue`, before anything is added. An add that fails rejects the call; the spaces added before it stay, and pairing again with the same invitation and spaces adds the rest. On such a retry, a space where the agent already holds the chosen role counts as done, and one where it holds another rejects with `alreadyMember` before anything is added. A device's pairing that names `spaces` rejects with `invalidValue` (RFC 0009, "Accounts and devices"). */
    pair(request: {
      kind: "device" | "agent";
      invitation: Invitation;
      /** For an agent, the spaces it joins, each a space id with the role it gets there, a writer when `role` is left out. */
      spaces?: readonly {
        readonly space: Id;
        readonly role?: "reader" | "writer" | "admin";
      }[];
    }): Promise<{
      readonly answer: import("./account.ts").PairingAnswer;
      readonly added: readonly {
        readonly space: Id;
        readonly notice: import("./members.ts").Notice;
      }[];
      readonly askAdmins: readonly Id[];
    }>;
    /** On the device that pairs: the fingerprint of `invitation`, twelve blocks of five digits, for a person to compare with the one the new device shows under its own invitation before `pair` (RFC 0010, "Adding a device or an agent to an account", step 2). For a member waiting to be paired it is the member's own; for a certified invitation, its account's. A text the core does not read as an invitation fails with `invalidValue`. */
    pairingFingerprint(invitation: Invitation): Promise<string>;
    /** On the device that pairs: the same fingerprint `pairingFingerprint` gives as digits, as its 32 words from the PGP word list, written with the list's own capitals, for a person to compare with the words the new device shows under its own invitation, in eight blocks of four (RFC 0019, "The fingerprint as words"). A text the core does not read as an invitation fails with `invalidValue`. */
    pairingFingerprintWords(invitation: Invitation): Promise<readonly string[]>;
    /** The fingerprint of this database's own account, twelve blocks of five digits: the `account` that `members.list()` gives for this database's own member, the same on every device and agent of the account, for a person to compare on a device they trust after a pairing (RFC 0009, "Accounts and devices"). `null` while the database waits to be paired, and for a sub-agent, which holds no account. */
    fingerprint(): Promise<string | null>;
    /** The same fingerprint as its 32 words from the PGP word list, written with the list's own capitals, which an app shows in eight blocks of four (RFC 0019, "R2. The fingerprint as words"). `null` while the database waits to be paired, and for a sub-agent. */
    fingerprintWords(): Promise<readonly string[] | null>;
    /** Whether each word matches this database's own account fingerprint word at its position, counted from 1 as `fingerprintWords()` lists them; letter case and the spacing around a word do not matter. The app picks at least 3 positions at random at the moment it checks, never fixed or reused ones. It answers only whether all match, never which did not, and `false` on a database without an account. Fewer than 3 words, a position given twice, or a position outside 1 to 32 fail with `invalidValue`. */
    fingerprintWordsMatch(
      words: readonly { readonly position: number; readonly word: string }[],
    ): Promise<boolean>;
    /** On the new database, opened with `pairing: "request"`: takes the answer and makes it a device or an agent of the account; gives the notices of the pairing. */
    completePairing(
      answer: import("./account.ts").PairingAnswer,
    ): Promise<{ readonly notices: readonly import("./members.ts").Notice[] }>;
    /** On a database opened with `pairing: "request"` and a relay: asks the account whose identity is `identity`, 64 hexadecimal digits, to pair this database through the account's pairing mailbox at the relay (RFC 0019, "A request without a scan"). It fetches the account's mailbox record and checks it against the identity, seals this database's invitation to the mailbox key and posts it. An identity that is not 64 hexadecimal digits fails with `invalidValue` before anything reaches the relay; a relay that holds no mailbox for the account with `unknownMailbox`; a record that does not hold for the identity with `invalidCertificate`. While the relay cannot be reached, it waits for it. */
    requestPairing(request: {
      identity: string;
    }): Promise<import("./account.ts").PairingRequest>;
    /** On a database opened with `pairing: "request"` and a relay: tells the relay that this database waits for an answer from the account whose identity is `identity`, 64 hexadecimal digits, while a device of the account scans its invitation (RFC 0019, "One scan, the answer through the mailbox"). The app shows the invitation of `invitation()` as a QR code beside it. The new device takes an answer only from that account. An identity that is not 64 hexadecimal digits fails with `invalidValue` before anything reaches the relay; a relay that does not serve the account with `unknownMailbox`; a second wait or request while one is open with `notAllowed`. While the relay cannot be reached, it waits for it. */
    waitForPairing(wait: {
      identity: string;
    }): Promise<import("./account.ts").PairingWait>;
    /** On a device of the account, after the person scanned the new device's invitation: pairs it as `pair` does, an agent into the `spaces` named for it, and sends it the answer through the relay, sealed to the new device (RFC 0019, "One scan, the answer through the mailbox"). The spaces are checked as `pair` checks them, before the answer is sent. Gives the spaces it added the new device to, each with its notice, and those whose admins the app asks. Fails as `pair` does; with `pairingExpired` when the new device no longer waits for an answer from this account, and with `unknownMailbox` when the relay does not serve the account. The spaces are added only once the relay took the answer, so a refused answer adds the new device to none; an add that fails after that is tried again inside the call, and only when it still fails does the call fail with that add's error. Then `pair` with the same invitation, and for an agent the same spaces, run without asking the person, adds it to the spaces it is still missing from. In a browser, another tab that takes the database over while it waits for the relay ends it with `unavailable`, and it is not sent again: the app reads the account's devices to see whether the new device was added before it pairs again. */
    pairThroughRelay(pair: {
      kind: "device" | "agent";
      invitation: import("./members.ts").Invitation;
      /** For an agent, the spaces it joins, as `pair` takes them. */
      spaces?: readonly {
        readonly space: Id;
        readonly role?: "reader" | "writer" | "admin";
      }[];
    }): Promise<{
      readonly added: readonly {
        readonly space: string;
        readonly notice: import("./members.ts").Notice;
      }[];
      readonly askAdmins: readonly string[];
    }>;
    /** On a device of the account: the pairing requests in the account's mailbox (RFC 0019, "In the SDK"). The device follows the mailbox while the app subscribes, and stops when the last listener stops; without a listener, or on a database that holds no account key, `current()` is empty. */
    pairingRequests(): {
      /** The open requests, each with two positions picked anew. */
      current(): readonly import("./account.ts").IncomingPairing[];
      /** Calls `listener` with the open requests at once, and again whenever one arrives or closes. */
      subscribe(
        listener: (
          requests: readonly import("./account.ts").IncomingPairing[],
        ) => void,
      ): Stop;
    };
    /** The account's app spaces as its account space records them, the memberships of the account's devices it has not removed, in the order of their ids, each with `held`: whether this device is a member of the space and holds it open under this app's model, as `spaces.get` opens it. `caughtUp` is whether the account space has caught up with the relay, as its status reads `initialSyncComplete` with nothing `behind`; it is `false` without a relay (RFC 0010, "The account space"; NOC-1048). A new device of the account waits until `caughtUp` is true and every listed space is `held`: then it holds every space the account's devices recorded. A space no device of the account administers arrives only once one of its admins adds this device. The list is empty while the copy holds no account space, and on an agent's database, which keeps none. */
    spaces(): {
      /** The list now. */
      current(): Promise<{
        readonly spaces: readonly {
          readonly id: Id;
          readonly held: boolean;
        }[];
        readonly caughtUp: boolean;
      }>;
      /** Calls `listener` with the list once the core answered, and again whenever a space is recorded or its record goes, a space arrives or leaves, or `caughtUp` changes. */
      subscribe(
        listener: (list: {
          readonly spaces: readonly {
            readonly id: Id;
            readonly held: boolean;
          }[];
          readonly caughtUp: boolean;
        }) => void,
      ): Stop;
    };
    /** On a device of the account, with the recovery code the person typed: removes a lost device or an agent of the account from every space this device administers, and renews the account key so that the lost one's is no longer accepted (RFC 0010, "Losing a device"). Gives the spaces it was removed from, each with its notice, the spaces whose admins the app asks, and `accountKeyRenewed`. When another device of the account renewed the account key and this one has not taken the newer key yet, it takes it first, from the account space it holds or after the next sync, waiting a bounded time, and removes the member on top of it. Rejects with `accountKeyNotTaken` only when it cannot take that key in time: the app retries on its own after the next sync, without asking the user. Once 2 minutes have passed since this open database first rejected the member so, it rejects with `removalOverdue` instead, and the app tells the user plainly that the member is not removed yet. On a device whose own record the account space marks removed, which never takes a newer key, it rejects at once with `notAllowed`. Words that are not a recovery code reject with `invalidValue`, a code of another account with `notAllowed`. The words are never logged. */
    removeMember(
      member: string,
      options: { recover: string },
    ): Promise<{
      readonly removed: readonly {
        readonly space: Id;
        readonly notice: import("./members.ts").Notice;
      }[];
      readonly askAdmins: readonly Id[];
      readonly notice: import("./members.ts").Notice;
    }>;
    /** On a device of another account, or of the performer's own where every member of a space that may write belongs to it: signs off `request` with the account key in each space where the account may, checked against this copy, and names the others in `notSigned`. A database that holds no account key is refused with `notAllowed` (RFC 0009, "Erasing a person"). */
    signOff(request: import("./erase.ts").ErasureRequest): Promise<{
      readonly signOffs: import("./erase.ts").SignOffs;
      readonly notSigned: readonly Id[];
    }>;
  };
  /** The request to erase the person of `object`, one of the person's objects as this database read it: every space where this member may write and the person has a key. An object of no person is refused with `noPerson` (RFC 0009, "Erasing a person"; Carsten, 2026-11-15, NOC-326). */
  erasureRequest(object: object): Promise<import("./erase.ts").ErasureRequest>;
  /** Erases the person of `request` in every space `signOffs` signs off: one shred per space, each sign-off checked first; one that would not hold refuses the call with `invalidValue`, and nothing is written. Erasure does not reach devices that never come back online, copies made outside the database or unmarked free text, as its notice `erased` says. */
  erase(
    request: import("./erase.ts").ErasureRequest,
    signOffs: import("./erase.ts").SignOffs,
  ): Promise<import("./erase.ts").Erased>;
  /** Closes the database; every later call fails with `closed`, and every subscription stops. */
  close(): Promise<void>;
}

/** The options of `nc.open` in a browser (RFC 0009, "Open and close"). */
interface OpenOptions {
  /** The TypeScript model, `nc.model(...)`: types and handles. */
  // biome-ignore lint/suspicious/noExplicitAny: any model
  model: Record<string, any>;
  /** `model.lock.json`: the rules the core folds by. */
  lock: unknown;
  /** The relay's URL, or a function that gives it; without it, the database stays local. A token for the relay belongs in the query string, never in the path, since the sync status shows the path (NOC-495). The SDK calls a function before each connect, so a short-lived token is renewed when it reconnects (NOC-496): while the function throws, gives no `ws://` or `wss://` URL, or gives none within 30 s, `db.sync.current().error` is `relay_url_failed` and the SDK calls it again after a backoff; an answer after the 30 s is ignored. */
  relay?: string | (() => Promise<string>);
  /** Which database: 1 to 64 of a–z, 0–9, `-` and `_`; `"default"` when left out. */
  name?: string;
  /** `true`: a throwaway database for an app's tests, in the worker's memory with its keys: no OPFS, no `name`, no lock between tabs, gone when it closes or its tab goes, so several are open at once. `db.durability` reports `"temporary"`. Every change no relay confirmed goes with it, so never for a user's data. With `name`, it fails with `invalidValue` (RFC 0009, "Open and close"; NOC-810). */
  inMemory?: boolean;
  /** `"on-open"`, the default: ask the browser for persistent storage on open, without waiting; `"on-request"`: only when the app calls `db.durability.requestPersistent()` (RFC 0006). */
  persistentStorage?: "on-open" | "on-request";
  /** What `nc.open` does when this browser had the database open before and the browser has since dropped its files, as Chromium does with a private window's OPFS after ten minutes with no database open: `"refuse"`, the default, fails with `storageLost`; `"open-empty"` opens an empty copy under the same member keys (RFC 0006, NOC-445). */
  ifStorageLost?: "refuse" | "open-empty";
  /** `"request"`: open a new database to be paired to an account; its invitation carries no certificate yet (RFC 0010). */
  pairing?: "request";
  /** `"all"`: keep every stored file local, loading each as soon as the member holds its reference. Left out, the SDK loads a stored file only when the app asks for it with `space.files.keep`, and keeps the files this member wrote (RFC 0009, "Files"; RFC 0022, "On a member"). */
  files?: "all";
  /** The largest stored file this browser keeps, in bytes: 104857600, 100 MiB, when left out. `space.files.keep` of a larger file fails with `notCacheable`, and `files: "all"` skips such files; the app opens one with `space.files.save`. It applies in a browser only: with `core: tauri()` the device keeps any file (RFC 0022, "Large files in a browser"). */
  fileCacheLimit?: number;
  /** The twelve words of a recovery code, as the person typed them: recovers the account onto a new database, or onto one opened with `pairing: "request"` that waits to be paired, whose member key drawn for the pairing it drops, so a pairing answer for it fails with `invalidCertificate` (RFC 0010; NOC-710). Fails with `invalidValue`, and changes nothing, on a database that holds an account, or that waits and was already added to spaces. Never logged. */
  recover?: string;
  /** Fetches an admission from the app's backend for the account's identity, `db.account.identity`, and answers its text, `ncdb-admit-1:...`, or `ncdb-admit-2:...` with a file limit (RFC 0015, "In the SDK"). The SDK calls it when the relay refuses a new space, presents the answer and pushes the space again, once. When that fails, the space stays refused, and its genesis's entry in `space.status.refused` names why: `admission_failed` when the function throws, `admission_invalid` when its text is no admission, `admission_refused` when the relay does not take it. Nothing else of the space goes up then, and on each new connection the SDK pushes the genesis again and calls the function again. The app handles a string, never a key. */
  admission?: (identity: string) => Promise<string>;
  /** Where the core runs when not in the page's worker: `tauri()` from `@nocentraldb/sdk/tauri`, the core in a Tauri app's Rust process, on native SQLite and the platform keystore (RFC 0020). `persistentStorage` and `ifStorageLost` then have no effect, since native storage is never evicted. */
  core?: NativeCore;
}

/** Opens this member's database in the browser. */
export const open = (options: OpenOptions): Promise<Db> =>
  options.core === undefined
    ? connectWorker(options)
    : connectNative(options.core, options);

/** Adds `elements` to a set or to many links (RFC 0009, "Field operations per field type"). */
export const add = <E>(...elements: E[]): Elements<E> =>
  new SetElements(true, elements) as unknown as Elements<E>;

/** Removes `elements` from a set or from many links: the additions of each that the copy holds. */
export const remove = <E>(...elements: E[]): Elements<E> =>
  new SetElements(false, elements) as unknown as Elements<E>;
