// The public types of a rich-text field's binding (RFC 0013, "An editor:
// the binding"; NOC-461). They import only Yjs's types, so the SDK's API
// report shows them and nothing of the binding's internals.
import type * as Y from "yjs";
import type { KnownNames } from "./known.ts";
import type { ReadOnlyReason } from "./readonly.ts";

/** A rich-text field's vocabulary from the lock (NOC-553): its nodes and marks, without ProseMirror's `doc` and `text`. */
export interface Vocabulary {
  readonly nodes: readonly string[];
  readonly marks: readonly string[];
}

/**
 * Whether the editor shows the whole field and may change it (NOC-538,
 * Q2): `shown`; or `notFullyShown`, with its reason, which the guard
 * reports; or `readOnly`, when the member may only read the field or the
 * binding writes nothing more. A reader's binding whose document the
 * editor does not fully show also reports `readOnly`. A binding that is
 * read-only for a member of another account than the space's creating
 * account says so with `reason: "richTextOtherAccount"`, so an app can
 * tell it from a reader's. A binding that turned read-only because the
 * core refused one of its writes gives the refusal's code as the reason,
 * such as `notAllowed`, `notMember` or `tooLarge` (NOC-766). `notSaved`, with a code, when the editor shows
 * edits the core has not stored (NOC-734, NOC-728): `storageFull` or
 * `storageFailed`, when the core could not store a write, whose edits the
 * binding keeps and writes again on the next edit, on `retry()`, when the
 * page is hidden or at `close()`; `richTextForeignUpdate`, when the app
 * applied an update made by another `Y.Doc`, which no member could fold,
 * so the binding reloaded its document from the core without it. The
 * binding goes back to its status before at its next accepted write.
 */
export type RichTextStatus =
  | { readonly status: "shown" }
  | { readonly status: "notFullyShown"; readonly reason: string }
  | { readonly status: "readOnly"; readonly reason?: ReadOnlyReason }
  | {
      readonly status: "notSaved";
      readonly code: "storageFull" | "storageFailed" | "richTextForeignUpdate";
    };

/** A binding on a rich-text field, which `space.richText` opens. */
export interface RichTextBinding {
  /** The document the editor binds; a reload replaces it (`onReload`). */
  readonly doc: Y.Doc;
  /** Calls `listener` with the new document after a reload; answers a function that stops it. */
  onReload(listener: (doc: Y.Doc) => void): () => void;
  /** The status now. */
  readonly status: RichTextStatus;
  /** Calls `listener` with each new status; answers a function that stops it. */
  onStatus(listener: (status: RichTextStatus) => void): () => void;
  /** The one UndoManager every editor of the binding uses, so a rebuild keeps the undo history. */
  readonly undoManager: Y.UndoManager;
  /** Whether the member may write the field: a writer or an admin, of the space's creating account until a dependency update. */
  readonly writable: boolean;
  /** The field's vocabulary from the lock: the nodes and marks an editor for it must have (NOC-553). */
  readonly vocabulary: Vocabulary;
  /** Whether an IME composition is open in the editor: the binding holds its writes and pulls meanwhile, for at most 2 s. */
  composing(open: boolean): void;
  /** The names the editor knows beyond the vocabulary, its placeholders: the guard lets a deliberate deletion of them through. Each call replaces the names of the call before. */
  known(names: KnownNames): void;
  /** Writes at once what the binding holds unwritten, such as the edits of a write the core could not store (`notSaved`); answers when the core has answered. */
  retry(): Promise<void>;
  /** Writes what is left and gives the client id back. When the core cannot store what is left (`storageFull`, `storageFailed`), it rejects with that error and the binding stays open, with its edits, so the app can close it again. */
  close(): Promise<void>;
}
