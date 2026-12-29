/** Returns the package name; exists so the gates have real code to check. */
export function name(): string {
  return "@nocentraldb/sdk";
}

/** The account's recovery code (RFC 0009, "Accounts and devices"; NOC-316). */
export type { RecoveryCode } from "./account.ts";
/** An agent's anchored edits of a rich-text field: the read with a version, the edits and the value they make (RFC 0013, "An agent: anchored edits"; NOC-464). */
export type {
  AnchoredEdit,
  RichTextEdit,
  RichTextReading,
  RichTextVersion,
} from "./anchored.ts";
/** The causal version of objects that `space.version` gives and `space.compare` takes (RFC 0009, "The causal version of objects"; NOC-827). */
export type { Version } from "./causal.ts";
/** The TypeScript types of a database, a space and a transaction (RFC 0009, "Public names"; Carsten, 2026-11-12, NOC-274). */
/** The TypeScript types of a query and its page (RFC 0009, "Public names"; NOC-176 slice 2). */
export type { Db, Page, Query, Space, Tx } from "./db.ts";
/** The durability of the copy (RFC 0006, "What the SDK reports"; RFC 0009, "Public names"; NOC-315). */
export type { Durability } from "./durability.ts";
/** A rich-text field's binding, its status and its vocabulary (RFC 0013, "An editor: the binding"; NOC-461; the status as the owner decided on NOC-538, Q2). */
export type {
  RichTextBinding,
  RichTextStatus,
  Vocabulary,
} from "./editor.ts";
/** An erasure request, its sign-offs and what `db.erase` did (RFC 0009, "Erasing a person"; NOC-406). */
export type { Erased, ErasureRequest, SignOffs } from "./erase.ts";
/** A stored file, its state, what the app's cache needs of it, and a finished load (RFC 0009, "Files"; NOC-853). */
export type {
  NcFileEvent,
  NcFileInfo,
  NcFileState,
  NcStoredFile,
} from "./files.ts";
/** The names an editor declares beyond a rich-text field's vocabulary, its placeholders (NOC-461). */
export type { KnownNames } from "./known.ts";
export type { LaterEdit } from "./later.ts";
/** An invitation, and the notice a membership call returns (RFC 0009, "Invitations and members"; NOC-176 slice 4b). */
export type { Invitation, Notice } from "./members.ts";
/** A core that runs outside the page, natively, as `tauri()` from `@nocentraldb/sdk/tauri` gives it for `nc.open`'s `core` (RFC 0020). */
export type { NativeCore } from "./native.ts";
/** The schema functions of RFC 0005: `nc.model`, `nc.collection`, the field types and `nc.index`, and the types `nc.Infer` and `nc.Unknown`. */
export * as nc from "./nc.ts";
/** Why a rich-text binding is read-only for a member whose role writes: `richTextOtherAccount`, until a dependency update (RFC 0013, "A member of another account"; NOC-606), or the code of a write the core refused (NOC-766). */
export type { ReadOnlyReason } from "./readonly.ts";
/** A space's status (RFC 0009, "Sync and status"; NOC-176 slice 4). */
export type { SpaceStatus } from "./status.ts";
/** The sync report (RFC 0009, "Sync and status"; NOC-176 slice 4). */
export type { SyncStatus } from "./sync.ts";
/** A pairing answer, which a device of the account hands a new one (RFC 0009, "Accounts and devices"; NOC-316). Its own line, so that the export of `RecoveryCode` above stays as it was. */
export type PairingAnswer = import("./account.ts").PairingAnswer;
/** A pairing request this database posted through the relay, and one a device of the account shows (RFC 0019, "In the SDK"; NOC-732). */
export type PairingRequest = import("./account.ts").PairingRequest;
export type IncomingPairing = import("./account.ts").IncomingPairing;
/** The new device's wait for an answer through the relay, in the one-scan way (RFC 0019, "In the SDK"; NOC-733). */
export type PairingWait = import("./account.ts").PairingWait;
