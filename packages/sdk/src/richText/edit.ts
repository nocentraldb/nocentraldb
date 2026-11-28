// An agent's anchored edits of a rich-text field (RFC 0013, "An agent:
// anchored edits"; NOC-464): `space.readRichText` reads the field's
// Markdown with a version through the bridge's `richText.read`, and
// `nc.richText.edit(version, edits)` gives a value that a create or an
// update writes into that field, which the SDK sends as `{ $edit }`. The
// core keeps the version for 10 minutes from its last use (Carsten,
// 2026-11-27, NOC-566). Needs no Yjs, unlike the binding. A plain field, not
// a parameter property: `ncdb model build` runs the SDK's source under
// Node's type stripping, which supports only erasable syntax.

import { NcError } from "../error.ts";
import type { FirstDocument } from "../markdown.ts";
import * as texts from "../texts.ts";

/** A version of a rich-text field, as `readRichText` gives it: opaque, held by the database that read it for 10 minutes from its last use, its read or an edit made with it. */
export type RichTextVersion = string & { readonly "nc.richTextVersion": true };

/** A rich-text field's Markdown, with the version `nc.richText.edit` names. */
export interface RichTextReading {
  /** The document as Markdown, as `space.get` reads it; empty for a field nothing was written to. What an agent quotes from. */
  readonly markdown: string;
  /** The version the edits name. */
  readonly version: RichTextVersion;
}

/** One anchored edit: replace the Markdown `quote` with `replacement`; add the blocks of `insert` after the top-level block that holds the end of the quote `after`; or add the blocks of `append` at the end of the document. */
export type AnchoredEdit =
  | { readonly quote: string; readonly replacement: string }
  | { readonly after: string; readonly insert: string }
  | { readonly append: string };

/** An agent's anchored edits at a version it read, which only a rich-text field takes. It is a kind of `FirstDocument`, the other value only a rich-text field takes, so that a field that takes one takes the other. */
export interface RichTextEdit extends FirstDocument {
  readonly "nc.richTextEdit": true;
}

export class Anchored {
  readonly version: string;
  readonly edits: readonly AnchoredEdit[];

  constructor(version: string, edits: readonly AnchoredEdit[]) {
    this.version = version;
    this.edits = edits;
  }
}

/** The edits `edits`, in order, at `version`. */
export const edit = (
  version: RichTextVersion,
  edits: readonly AnchoredEdit[],
): RichTextEdit => new Anchored(version, [...edits]) as unknown as RichTextEdit;

type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;

/** The space's `readRichText`. */
export const readRichTextOf =
  (
    ask: Ask,
    space: string,
    nameOf: (collection: object) => string,
    supported: () => boolean,
  ) =>
  async (
    collection: object,
    id: string,
    field: string,
  ): Promise<RichTextReading> => {
    if (!supported()) {
      throw new NcError("notSupported", texts.RICH_TEXT_NOT_SUPPORTED);
    }
    const read = (await ask("richText.read", {
      space,
      collection: nameOf(collection),
      id,
      field,
    })) as { markdown: string; version: string };
    return {
      markdown: read.markdown,
      version: read.version as RichTextVersion,
    };
  };
