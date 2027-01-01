// file: account.d.ts
type Id = string;
export interface RecoveryCode {
    words(): readonly string[];
    challenge(): readonly [number, number];
    confirm(answers: readonly [string, string]): Promise<void>;
}
export interface PairingAnswer {
    toString(): string;
}
export declare const pairingAnswer: (text: string) => PairingAnswer;
export interface PairingRequest {
    readonly challenged: Promise<{
        readonly positions: readonly [number, number];
        readonly words: readonly [string, string];
    }>;
    readonly until: Date;
    readonly completed: Promise<{
        readonly notices: readonly import("./members.ts").Notice[];
    }>;
    withdraw(): Promise<void>;
}
export interface PairingWait {
    readonly until: Date;
    readonly completed: Promise<{
        readonly notices: readonly import("./members.ts").Notice[];
    }>;
    withdraw(): Promise<void>;
}
export interface IncomingPairing {
    readonly kind: "device" | "agent";
    readonly memberId: string;
    readonly postedAt: Date;
    readonly until: Date;
    challenge(): Promise<readonly [number, number]>;
    accept(answers: readonly [string, string], options?: {
        readonly spaces?: readonly {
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
    decline(): Promise<void>;
}
export {};
// file: anchored.d.ts
import type { FirstDocument } from "./markdown.ts";
export type RichTextVersion = string & {
    readonly "nc.richTextVersion": true;
};
export interface RichTextReading {
    readonly markdown: string;
    readonly version: RichTextVersion;
}
export type AnchoredEdit = {
    readonly quote: string;
    readonly replacement: string;
} | {
    readonly after: string;
    readonly insert: string;
} | {
    readonly append: string;
};
export interface RichTextEdit extends FirstDocument {
    readonly "nc.richTextEdit": true;
}
export declare class Anchored {
    readonly version: string;
    readonly edits: readonly AnchoredEdit[];
    constructor(version: string, edits: readonly AnchoredEdit[]);
}
export declare const edit: (version: RichTextVersion, edits: readonly AnchoredEdit[]) => RichTextEdit;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
export declare const readRichTextOf: (ask: Ask, space: string, nameOf: (collection: object) => string, supported: () => boolean) => (collection: object, id: string, field: string) => Promise<RichTextReading>;
export {};
// file: causal.d.ts
import type { Space } from "./db.ts";
type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
export type Version = string;
export declare const causalOf: (ask: Ask, space: Id) => Pick<Space, "version" | "compare">;
export {};
// file: db.d.ts
import type { RecoveryCode } from "./account.ts";
import type { RichTextReading } from "./anchored.ts";
import type { Durability, ViewStatus } from "./durability.ts";
import type { LaterEdit } from "./later.ts";
import type { FirstDocument } from "./markdown.ts";
import type { Invitation, Members } from "./members.ts";
import type { NativeCore } from "./native.ts";
import type { Infer, model } from "./nc.ts";
import type { SpaceStatus } from "./status.ts";
import type { SyncStatus } from "./sync.ts";
type AnyCollection = Parameters<typeof model>[0][string];
type Id = string;
interface Elements<E> {
    readonly "nc.elements": E;
}
type ReferenceForms = {
    readonly $space: Id;
    readonly $id: Id;
} | Id;
type Write<T> = [T] extends [readonly (infer E)[] | undefined] ? Elements<E> : [T] extends [{
    space: Id;
    id: Id;
} | undefined] ? Exclude<T, undefined> | ReferenceForms | null : [T] extends [{
    bytes: Uint8Array;
} | undefined] ? InlineFileWrite | null : Exclude<T, undefined> | null;
type InlineFileWrite = {
    bytes: Uint8Array;
    name?: string;
    type?: string;
};
type FieldsOf<C> = C extends {
    readonly "nc.collection": infer F;
} ? F : never;
type Values<C> = C extends AnyCollection ? {
    [K in keyof Infer<C>]?: ([FieldsOf<C>[K & keyof FieldsOf<C>]] extends [
        {
            readonly "nc.richText": true;
        }
    ] ? FirstDocument : Write<Infer<C>[K]>) | undefined;
} : never;
type Read<C> = C extends AnyCollection ? Infer<C> & {
    readonly $id: Id;
    readonly $space: Id;
    readonly $deleted: boolean;
    readonly $moved?: {
        readonly space: Id;
    };
} : never;
interface Cursor {
    toString(): string;
}
export interface Query<T, E extends readonly unknown[] = readonly []> {
    where(...values: E): Query<T>;
    equal(...values: E): Query<T>;
    take(n: number): Query<T, E>;
    after(cursor: Cursor): Query<T, E>;
    readonly "nc.query"?: T;
}
export interface Page<T> {
    readonly items: T[];
    readonly cursor: Cursor | undefined;
    readonly hasMore: boolean;
}
type Stop = () => void;
interface Change {
    readonly space: Id;
    readonly collection: string;
    readonly ids: readonly Id[];
    readonly origin: "local" | "remote";
}
interface Written {
    readonly change: string;
    readonly ids: readonly Id[];
}
export interface Tx {
    create<C extends AnyCollection>(collection: C, values: Values<C>): C extends {
        readonly "nc.edge": true;
    } ? void : Id;
    update<C extends AnyCollection>(collection: C, id: Id, values: Values<C>): void;
    delete(collection: AnyCollection, id: Id): void;
    restore(collection: AnyCollection, id: Id): void;
}
export interface Space {
    readonly id: Id;
    readonly members: Members;
    sourceOf(copy: Id): Promise<{
        readonly space: Id;
        readonly id: Id;
    } | undefined>;
    copyOf(sourceSpace: Id, source: Id): Promise<Id | undefined>;
    readonly references: import("./references.ts").References;
    leave(): Promise<{
        readonly notice: import("./members.ts").Notice;
    }>;
    readonly erasures: {
        list(): Promise<ErasureEntry[]>;
        takeBack(shred: string): Promise<import("./members.ts").Notice>;
    };
    version(ids: readonly Id[]): Promise<import("./causal.ts").Version>;
    compare(a: import("./causal.ts").Version, b: import("./causal.ts").Version): Promise<"before" | "after" | "equal" | "concurrent" | "unknown">;
    readonly files: import("./files.ts").SpaceFiles;
    readonly status: {
        current(): SpaceStatus;
        subscribe(listener: (status: SpaceStatus) => void): Stop;
    };
    move(objects: readonly object[], destination: Space): Promise<{
        readonly notice: import("./members.ts").Notice;
        readonly ids: readonly Id[];
        readonly clearedLinks: number;
        readonly conflicts: readonly {
            readonly id: Id;
            readonly field: string;
        }[];
    }>;
    readonly moves: {
        laterEdits(): Promise<{
            readonly id: Id;
            readonly space: Id;
            readonly edits: readonly LaterEdit[];
        }[]>;
        carryOver(edits: readonly LaterEdit[]): Promise<Written>;
        conflicts(): Promise<{
            readonly id: Id;
            readonly space: Id;
            readonly lost: readonly Id[];
        }[]>;
    };
    write(record: (tx: Tx) => void): Promise<Written>;
    richText(collection: AnyCollection, id: Id, field: string): Promise<import("./editor.ts").RichTextBinding>;
    readRichText(collection: AnyCollection, id: Id, field: string): Promise<RichTextReading>;
    create<C extends AnyCollection>(collection: C, values: Values<C>): Promise<Written>;
    update<C extends AnyCollection>(collection: C, id: Id, values: Values<C>): Promise<Written>;
    delete(collection: AnyCollection, id: Id): Promise<Written>;
    restore(collection: AnyCollection, id: Id): Promise<Written>;
    get<C extends AnyCollection>(collection: C, id: Id): Promise<Read<C> | undefined>;
    find<T>(query: Query<T, readonly unknown[]>): Promise<Page<T>>;
    subscribe<T>(query: Query<T, readonly unknown[]>, listener: (page: Page<T>) => void): Stop;
    subscribe<C extends AnyCollection>(collection: C, id: Id, listener: (object: Read<C> | undefined) => void): Stop;
}
interface ErasureEntry {
    readonly shred: string;
    readonly state: "final" | "provisional" | "takenBack" | "waiting";
    readonly performer: {
        readonly id: string;
        readonly account: string;
    };
    readonly signOff: string;
    readonly members: readonly {
        readonly id: string;
        readonly account: string;
        readonly current: boolean;
        readonly acknowledged: "deleted" | "seen" | "missing";
    }[];
}
interface SpaceEntry {
    readonly id: Id;
    readonly role: string | null;
    readonly joining: boolean;
    readonly model: "ours" | "another" | null;
}
export interface Db {
    readonly spaces: {
        create(): Promise<Space>;
        get(id: Id): Promise<Space>;
        list(): Promise<SpaceEntry[]>;
        subscribe(listener: (spaces: SpaceEntry[]) => void): Stop;
        createAdHoc(options: {
            copy: readonly object[];
            personal?: boolean;
            local?: boolean;
        }): Promise<{
            readonly space: Space;
            readonly notice: import("./members.ts").Notice;
            readonly copies: readonly {
                readonly source: Id;
                readonly copy: Id;
            }[];
            readonly clearedLinks: number;
            readonly pluginFieldsNotCopied: number;
        }>;
    };
    find<T>(query: Query<T, readonly unknown[]>): Promise<Page<T>>;
    subscribe<T>(query: Query<T, readonly unknown[]>, listener: (page: Page<T>) => void): Stop;
    readonly changes: {
        subscribe(listener: (change: Change) => void): Stop;
    };
    invitation(): Promise<Invitation>;
    readonly member: string;
    readonly sync: {
        current(): SyncStatus;
        subscribe(listener: (status: SyncStatus) => void): Stop;
        pause(): Promise<void>;
        resume(): Promise<void>;
        isConfirmed(change: string): Promise<boolean>;
        confirmed(change: string): Promise<void>;
    };
    readonly files: import("./files.ts").DbFiles;
    readonly durability: {
        current(): Durability;
        subscribe(listener: (durability: Durability) => void): Stop;
        requestPersistent(): Promise<boolean>;
    };
    readonly view: {
        current(): ViewStatus;
        subscribe(listener: (view: ViewStatus) => void): Stop;
    };
    readonly account: {
        readonly identity: string | null;
        readonly origin: "created" | "paired" | "recovered" | null;
        sign(context: string, bytes: Uint8Array): Promise<Uint8Array>;
        recoveryCode(): Promise<RecoveryCode | null>;
        recovered(): Promise<import("./members.ts").Notice | null>;
        pair(request: {
            kind: "device" | "agent";
            invitation: Invitation;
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
        pairingFingerprint(invitation: Invitation): Promise<string>;
        pairingFingerprintWords(invitation: Invitation): Promise<readonly string[]>;
        fingerprint(): Promise<string | null>;
        fingerprintWords(): Promise<readonly string[] | null>;
        fingerprintWordsMatch(words: readonly {
            readonly position: number;
            readonly word: string;
        }[]): Promise<boolean>;
        completePairing(answer: import("./account.ts").PairingAnswer): Promise<{
            readonly notices: readonly import("./members.ts").Notice[];
        }>;
        requestPairing(request: {
            identity: string;
        }): Promise<import("./account.ts").PairingRequest>;
        waitForPairing(wait: {
            identity: string;
        }): Promise<import("./account.ts").PairingWait>;
        pairThroughRelay(pair: {
            kind: "device" | "agent";
            invitation: import("./members.ts").Invitation;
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
        pairingRequests(): {
            current(): readonly import("./account.ts").IncomingPairing[];
            subscribe(listener: (requests: readonly import("./account.ts").IncomingPairing[]) => void): Stop;
        };
        spaces(): {
            current(): Promise<{
                readonly spaces: readonly {
                    readonly id: Id;
                    readonly held: boolean;
                }[];
                readonly caughtUp: boolean;
            }>;
            subscribe(listener: (list: {
                readonly spaces: readonly {
                    readonly id: Id;
                    readonly held: boolean;
                }[];
                readonly caughtUp: boolean;
            }) => void): Stop;
        };
        removeMember(member: string, options: {
            recover: string;
        }): Promise<{
            readonly removed: readonly {
                readonly space: Id;
                readonly notice: import("./members.ts").Notice;
            }[];
            readonly askAdmins: readonly Id[];
            readonly notice: import("./members.ts").Notice;
        }>;
        signOff(request: import("./erase.ts").ErasureRequest): Promise<{
            readonly signOffs: import("./erase.ts").SignOffs;
            readonly notSigned: readonly Id[];
        }>;
    };
    erasureRequest(object: object): Promise<import("./erase.ts").ErasureRequest>;
    erase(request: import("./erase.ts").ErasureRequest, signOffs: import("./erase.ts").SignOffs): Promise<import("./erase.ts").Erased>;
    close(): Promise<void>;
}
interface OpenOptions {
    model: Record<string, any>;
    lock: unknown;
    relay?: string | (() => Promise<string>);
    name?: string;
    inMemory?: boolean;
    persistentStorage?: "on-open" | "on-request";
    ifStorageLost?: "refuse" | "open-empty";
    pairing?: "request";
    files?: "all";
    fileCacheLimit?: number;
    recover?: string;
    admission?: (identity: string) => Promise<string>;
    core?: NativeCore;
}
export declare const open: (options: OpenOptions) => Promise<Db>;
export declare const add: <E>(...elements: E[]) => Elements<E>;
export declare const remove: <E>(...elements: E[]) => Elements<E>;
export {};
// file: deletion.d.ts
import type { NativeCore } from "./native.ts";
export interface DeleteOptions {
    name: string;
    discardUnconfirmed?: boolean;
    core?: NativeCore;
}
export declare const deleteDatabase: (options: DeleteOptions) => Promise<void>;
// file: durability.d.ts
export interface Durability {
    readonly storage: "persistent" | "best-effort" | "temporary";
    readonly unconfirmed: number;
    readonly oldestUnconfirmedAt: number | null;
    readonly atRisk: boolean;
    readonly waitingForTab: boolean;
    readonly droppedEdits: readonly DroppedEdit[];
}
export interface DroppedEdit {
    readonly space: string;
    readonly collection: string;
    readonly id: string;
    readonly field: string;
    readonly reason: "clientIdTaken" | "refused" | "unreadable";
    readonly code?: string;
}
export interface ViewStatus {
    readonly rebuild: {
        readonly folded: number;
        readonly total: number;
    } | null;
}
// file: editor.d.ts
import type * as Y from "yjs";
import type { KnownNames } from "./known.ts";
import type { ReadOnlyReason } from "./readonly.ts";
export interface Vocabulary {
    readonly nodes: readonly string[];
    readonly marks: readonly string[];
}
export type RichTextStatus = {
    readonly status: "shown";
} | {
    readonly status: "notFullyShown";
    readonly reason: string;
} | {
    readonly status: "readOnly";
    readonly reason?: ReadOnlyReason;
} | {
    readonly status: "notSaved";
    readonly code: "storageFull" | "storageFailed" | "richTextForeignUpdate";
};
export interface RichTextBinding {
    readonly doc: Y.Doc;
    onReload(listener: (doc: Y.Doc) => void): () => void;
    readonly status: RichTextStatus;
    onStatus(listener: (status: RichTextStatus) => void): () => void;
    readonly undoManager: Y.UndoManager;
    readonly writable: boolean;
    readonly vocabulary: Vocabulary;
    composing(open: boolean): void;
    known(names: KnownNames): void;
    retry(): Promise<void>;
    close(): Promise<void>;
}
// file: erase.d.ts
import type { Notice } from "./members.ts";
type Id = string;
export interface ErasureRequest {
    toString(): string;
}
export interface SignOffs {
    toString(): string;
}
export interface Erased {
    readonly shreds: readonly {
        readonly space: Id;
        readonly shred: string;
        readonly provisional: boolean;
    }[];
    readonly skipped: readonly {
        readonly space: Id;
        readonly reason: "noSignOff" | "notWriter" | "noKey";
    }[];
    readonly notice: Notice;
}
export declare const erasureRequest: (text: string) => ErasureRequest;
export declare const signOffs: (text: string) => SignOffs;
export {};
// file: error.d.ts
export declare class NcError extends Error {
    readonly code: string;
    readonly ids: readonly string[];
    readonly fingerprint?: string;
    readonly position?: 1 | 2;
    readonly triesLeft?: number;
    readonly reason?: "lapsed" | "withdrawn" | "answered" | "notWaiting" | "replaced";
    constructor(code: string, message: string, ids?: readonly string[], fingerprint?: string, fields?: {
        readonly position?: 1 | 2;
        readonly triesLeft?: number;
        readonly reason?: "lapsed" | "withdrawn" | "answered" | "notWaiting" | "replaced";
    });
}
// file: files.d.ts
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
type Stop = () => void;
export interface NcStoredFile {
    readonly id: string;
    readonly name?: string;
    readonly type: string;
    readonly size: number;
}
export type NcFileState = "here" | "remote" | "fetching" | "waiting" | "erased" | "damaged";
export interface NcFileInfo {
    readonly size: number;
    readonly local: boolean;
    readonly lastOpened?: Date;
}
export interface NcFileEvent {
    readonly space: string;
    readonly file: NcStoredFile;
    readonly state: NcFileState;
}
interface OpenedFile {
    readonly state: NcFileState;
    readonly size: number;
    readonly received?: number;
    readonly author?: string;
    bytes(): Promise<Uint8Array>;
    blob(): Promise<Blob>;
    stream(): ReadableStream<Uint8Array>;
}
export interface SpaceFiles {
    add(bytes: Uint8Array | Blob, options?: {
        name?: string;
        type?: string;
    }): Promise<NcStoredFile>;
    open(file: NcStoredFile): Promise<OpenedFile>;
    keep(file: NcStoredFile): Promise<void>;
    release(file: NcStoredFile): Promise<void>;
    info(file: NcStoredFile): Promise<NcFileInfo>;
    save(file: NcStoredFile, sink: WritableStream<Uint8Array>): Promise<void>;
    subscribe(file: NcStoredFile, listener: (state: NcFileState) => void): Stop;
}
export interface DbFiles {
    localSize(): Promise<number>;
    subscribe(listener: (event: NcFileEvent) => void): Stop;
}
export declare const storedFileOf: (raw: unknown) => NcStoredFile | undefined;
export declare const storedFileToCore: (file: unknown) => {
    $file: string;
    space: string;
} | undefined;
export declare const filesOf: (asked: Ask, closed: () => boolean) => {
    space: (id: string) => SpaceFiles;
    db: DbFiles;
    heard: (message: {
        event?: string;
    }) => boolean;
    reopened: () => void;
    clear: () => void;
};
export {};
// file: index.d.ts
export declare function name(): string;
export type { RecoveryCode } from "./account.ts";
export type { AnchoredEdit, RichTextEdit, RichTextReading, RichTextVersion, } from "./anchored.ts";
export type { Version } from "./causal.ts";
export type { Db, Page, Query, Space, Tx } from "./db.ts";
export type { Durability } from "./durability.ts";
export type { RichTextBinding, RichTextStatus, Vocabulary, } from "./editor.ts";
export type { Erased, ErasureRequest, SignOffs } from "./erase.ts";
export type { NcFileEvent, NcFileInfo, NcFileState, NcStoredFile, } from "./files.ts";
export type { KnownNames } from "./known.ts";
export type { LaterEdit } from "./later.ts";
export type { Invitation, Notice } from "./members.ts";
export type { NativeCore } from "./native.ts";
export * as nc from "./nc.ts";
export type { ReadOnlyReason } from "./readonly.ts";
export type { SpaceStatus } from "./status.ts";
export type { SyncStatus } from "./sync.ts";
export type PairingAnswer = import("./account.ts").PairingAnswer;
export type PairingRequest = import("./account.ts").PairingRequest;
export type IncomingPairing = import("./account.ts").IncomingPairing;
export type PairingWait = import("./account.ts").PairingWait;
// file: known.d.ts
export interface KnownNames {
    readonly nodes: readonly string[];
    readonly marks: readonly string[];
    readonly attributes?: Readonly<Record<string, readonly string[]>>;
}
// file: later.d.ts
type Id = string;
export type LaterEdit = {
    readonly id: Id;
    readonly change: string;
    readonly position: number;
    readonly kind: "set";
    readonly field: string;
    readonly value: unknown;
} | {
    readonly id: Id;
    readonly change: string;
    readonly position: number;
    readonly kind: "add" | "remove";
    readonly field: string;
    readonly elements: readonly unknown[];
} | {
    readonly id: Id;
    readonly change: string;
    readonly position: number;
    readonly kind: "delete" | "restore" | "other";
};
export {};
// file: markdown.d.ts
export interface FirstDocument {
    readonly "nc.firstDocument": true;
}
export declare class Markdown {
    readonly markdown: string;
    constructor(markdown: string);
}
export declare const fromMarkdown: (markdown: string) => FirstDocument;
// file: members.d.ts
export interface Invitation {
    readonly fingerprint?: string;
    readonly fingerprintWords?: readonly string[];
    readonly member?: string;
    toString(): string;
}
export interface Notice {
    readonly code: string;
    readonly text: string;
}
type Role = "reader" | "writer" | "admin";
interface Member {
    readonly id: string;
    readonly account: string;
    readonly linkedTo: string | null;
    readonly kind: "device" | "agent" | "subAgent";
    readonly parent?: string;
    readonly role: Role | null;
    readonly self: boolean;
}
export interface Members {
    add(invitations: Invitation | readonly Invitation[], options?: {
        role?: Role;
        fingerprint?: string;
    }): Promise<{
        readonly notice: Notice;
    }>;
    list(): Promise<Member[]>;
    setRole(member: string, role: Role): Promise<{
        readonly notice: Notice;
    }>;
    remove(member: string): Promise<{
        readonly notice: Notice;
    }>;
}
export declare const invitation: (text: string) => Invitation;
export {};
// file: native.d.ts
declare const native: unique symbol;
export interface NativeCore {
    readonly [native]: true;
}
export {};
// file: nc.d.ts
import { edit } from "./anchored.ts";
import type { Query } from "./db.ts";
import type { NcStoredFile } from "./files.ts";
import { fromMarkdown } from "./markdown.ts";
interface Value<T = unknown, D extends boolean = false> {
    readonly "nc.reads": T;
    readonly "nc.deprecated": D;
}
interface Field<T = unknown, D extends boolean = false> extends Value<T, D> {
    personal(options: {
        person: string;
    }): Field<T, D>;
    describe(text: string): Field<T, D>;
    deprecated(reason: string): Field<T, true>;
}
interface Ref<D extends boolean = false, T extends string = string> extends Value<Target, D> {
    readonly "nc.targets": T;
    describe(text: string): Ref<D, T>;
    deprecated(reason: string): Ref<true, T>;
}
type TargetNames<T extends string | readonly string[]> = T extends readonly (infer N extends string)[] ? N : T & string;
interface RichText<D extends boolean = false> extends Value<string, D> {
    readonly "nc.richText": true;
    describe(text: string): RichText<D>;
    deprecated(reason: string): RichText<true>;
}
type Fields = Record<string, Value<unknown, boolean>>;
interface Collection<F extends Fields = Fields, D extends boolean = false, I extends Indexes = Indexes, E extends boolean = boolean, M = unknown> {
    readonly "nc.collection": F;
    readonly "nc.deprecated": D;
    readonly "nc.edge": E;
    readonly indexes: {
        readonly [K in keyof I]: Query<ItemOf<F, I[K], M>, EqualOf<F, I[K], M>>;
    };
    deprecated(reason: string): Collection<F, true, I, E, M>;
}
type Indexes = Record<string, Index>;
type Readable<F extends Fields> = {
    [K in keyof F as F[K] extends Value<unknown, true> ? never : K]?: F[K]["nc.reads"];
};
type Item<F extends Fields> = Readable<F> & {
    readonly $id: ObjectId;
    readonly $space: SpaceId;
    readonly $deleted: boolean;
};
type EqualValues<F extends Fields, K extends readonly string[], N extends number, M, Taken extends readonly unknown[] = []> = Taken["length"] extends N ? Taken : K extends readonly [
    infer H extends string,
    ...infer R extends readonly string[]
] ? EqualValues<F, R, N, M, [
    ...Taken,
    Exclude<KeyReads<F, H, M>, undefined> | null
]> : Taken;
type KeyReads<F extends Fields, H extends string, M> = H extends `${infer R}.${infer G}` ? unknown extends M ? unknown : TargetFields<M, RefTargets<F, R>>[G & keyof TargetFields<M, RefTargets<F, R>>]["nc.reads"] : F[H & keyof F]["nc.reads"];
type RefTargets<F extends Fields, R extends string> = F[R & keyof F] extends Ref<boolean, infer T> ? T : never;
type TargetFields<M, T> = FieldsOf<M[T & keyof M]>;
type FieldsOf<C> = C extends Collection<infer F, boolean, Indexes, boolean, unknown> ? F : Fields;
type ThroughRefs<K extends readonly string[]> = K[number] extends infer H ? H extends `${infer R}.${string}` ? R : never : never;
type ItemOf<F extends Fields, X, M> = X extends Index<infer K> ? [ThroughRefs<K>] extends [never] ? Item<F> : Item<F> & {
    readonly $targets: {
        readonly [R in ThroughRefs<K>]: Item<TargetFields<M, RefTargets<F, R>>>;
    };
} : Item<F>;
type EqualOf<F extends Fields, X, M = unknown> = X extends Index<infer K, infer N> ? EqualValues<F, K, N, M> : readonly [];
type InModel<C, M> = {
    [K in keyof C]: C[K] extends Collection<infer F, infer D, infer I, infer E, unknown> ? Collection<F, D, I, E, M> : C[K];
};
type Visible<C> = {
    [K in keyof C as C[K] extends Collection<Fields, true> ? never : K]: C[K];
};
export type Unknown = {
    unknown: string;
};
export type Infer<C extends Collection<Fields, boolean>> = C extends Collection<infer F, false> ? {
    [K in keyof F as F[K] extends Value<unknown, true> ? never : K]?: F[K]["nc.reads"];
} : never;
interface Named {
    readonly "nc.named": true;
}
interface Index<K extends readonly string[] = readonly string[], N extends number = number> {
    readonly "nc.index": true;
    readonly "nc.fields": K;
    readonly "nc.equal": N;
}
type Names<E extends readonly (string | {
    field: string;
})[]> = {
    [P in keyof E]: E[P] extends string ? E[P] : E[P] extends {
        field: infer N extends string;
    } ? N : never;
};
type ObjectId = string;
type SpaceId = string;
type Target = {
    space: SpaceId;
    id: ObjectId;
};
type InlineFile = {
    bytes: Uint8Array;
    name?: string;
    type: string;
    size: number;
};
export declare function model<C extends Record<string, Collection<Fields, boolean>>>(collections: C): InModel<Visible<C>, C>;
export declare function collection<F extends Fields, const I extends Indexes = Record<never, never>>(fields: F, options?: {
    computed?: Record<string, Named>;
    views?: Record<string, Named>;
    indexes?: I;
}): Collection<F, false, I, false>;
type Ends = Record<string, string | readonly string[]>;
type EndFields<E extends Ends> = {
    [K in keyof E]: Ref<false, TargetNames<E[K]>>;
};
type EndIndexes<E extends Ends> = {
    [K in keyof E & string as `by${Capitalize<K>}`]: Index<[K], 1>;
};
export declare function edge<const E extends Ends, F extends Fields = Record<never, never>, const I extends Indexes = Record<never, never>>(ends: E, fields?: F, options?: {
    computed?: Record<string, Named>;
    views?: Record<string, Named>;
    indexes?: I;
}): Collection<EndFields<E> & F, false, EndIndexes<E> & I, true>;
export declare const string: () => Field<string>;
export declare const int: () => Field<number>;
export declare const float: () => Field<number>;
export declare const boolean: () => Field<boolean>;
export declare const oneOf: <const O extends readonly string[]>(options: O) => Field<O[number] | Unknown>;
export declare const date: () => Field<string>;
export declare const timestamp: () => Field<Date>;
export declare const set: <T>(element: Field<T>) => Field<T[]>;
export declare const link: (target: string | readonly string[]) => Field<ObjectId>;
export declare const links: (target: string | readonly string[]) => Field<ObjectId[]>;
export declare const ref: <const T extends string | readonly string[]>(target: T) => Ref<false, TargetNames<T>>;
export declare const richText: ((options?: {
    vocabulary?: {
        nodes?: readonly string[];
        marks?: readonly string[];
    };
}) => RichText) & {
    fromMarkdown: typeof fromMarkdown;
    edit: typeof edit;
};
export declare const file: {
    (options: {
        inline: true;
    }): Field<InlineFile>;
    (options?: {
        inline?: false;
    }): Field<NcStoredFile>;
};
export declare const stream: () => Field<never>;
export declare const reach: (..._args: unknown[]) => Named;
export declare const view: (..._args: unknown[]) => Named;
type NamedIndex<W extends readonly string[] = readonly string[], O extends readonly string[] = readonly string[]> = {
    where?: W;
    orderBy?: O;
    scope?: "space";
};
type Unsigned<O extends readonly string[]> = {
    [P in keyof O]: O[P] extends `-${infer N}` ? N : O[P];
};
export declare function index<const W extends readonly string[] = readonly [], const O extends readonly string[] = readonly []>(spec: NamedIndex<W, O>): Index<[...W, ...Unsigned<O>], W["length"]>;
export declare function index<const K extends readonly (string | {
    field: string;
    direction: "asc" | "desc";
})[], const N extends number = 0>(fields: K, options?: {
    equal?: N;
    scope?: "space";
}): Index<Names<K>, N>;
export { pairingAnswer } from "./account.ts";
export { add, open, remove } from "./db.ts";
export { deleteDatabase } from "./deletion.ts";
export { erasureRequest, signOffs } from "./erase.ts";
export { NcError as Error } from "./error.ts";
export { invitation } from "./members.ts";
export { verifyAccountSignature } from "./signature.ts";
export { fingerprintWordList } from "./words.ts";
// file: readonly.d.ts
export type ReadOnlyReason = string;
// file: references.d.ts
type Id = string;
type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
export interface StaleReference {
    readonly collection: string;
    readonly id: Id;
    readonly field: string;
    readonly now: {
        readonly space: Id;
        readonly id: Id;
    };
}
export interface References {
    throughTraces(): Promise<StaleReference[]>;
    follow(stale: readonly StaleReference[]): Promise<{
        readonly change: string;
        readonly ids: readonly Id[];
    }>;
}
export declare const referencesOf: (ask: Ask, space: Id) => References;
export {};
// file: signature.d.ts
export declare const verifyAccountSignature: (identity: string, context: string, bytes: Uint8Array, signature: Uint8Array) => Promise<number | null>;
// file: status.d.ts
export interface SpaceStatus {
    readonly role: "reader" | "writer" | "admin" | "removed";
    readonly initialSyncComplete: boolean;
    readonly behind: number;
    readonly gaps: readonly string[];
    readonly parked: Readonly<Record<string, number>>;
    readonly newestModel?: number;
    readonly rejected: Readonly<Record<string, number>>;
    readonly refused: readonly {
        readonly change: string;
        readonly code: string;
    }[];
    readonly lostGrants: readonly string[];
    readonly equivocations: readonly string[];
    readonly exposed: boolean;
    readonly waitingForKey: boolean;
    readonly badPersonKeyRecords: readonly string[];
    readonly missingPersonKeys: number;
    readonly provisionalErasures: readonly ProvisionalErasure[];
    readonly onlyMember: boolean;
    readonly filesWaiting: number;
    readonly fileQuota: boolean;
}
interface ProvisionalErasure {
    readonly change: string;
    readonly age: number;
    readonly canUndo: boolean;
    readonly performer: string;
    readonly notice: {
        readonly code: string;
        readonly text: string;
    };
}
export {};
// file: sync.d.ts
export interface SyncStatus {
    readonly connection: "connected" | "connecting" | "offline" | "paused" | "none";
    readonly relay?: string;
    readonly unconfirmed: number;
    readonly refused: number;
    readonly epochChanged: boolean;
    readonly error?: string;
}
// file: words.d.ts
export declare const PGP_WORD_LIST: string;
export declare const fingerprintWordList: (position: number) => readonly string[];
