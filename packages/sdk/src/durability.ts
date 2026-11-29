// The types of the durability of the copy and of the view's report
// (NOC-315, slice 3; RFC 0006, "What the SDK reports"; RFC 0009, "Sync and
// status"; the shapes the owner decided on NOC-317, Carsten, 2026-11-14).
// What follows them is in durabilityReport.ts.

/** What this copy would lose if the browser deleted it now (RFC 0006, "What the SDK reports"). */
export interface Durability {
  /** `"persistent"`: native, or the browser keeps the copy; `"best-effort"`: the browser may delete it; `"temporary"`: in memory, as Node.js's `inMemory` opens it; a browser never reports it. */
  readonly storage: "persistent" | "best-effort" | "temporary";
  /** This member's changes the relay has not confirmed: they exist only on this device. */
  readonly unconfirmed: number;
  /** When the oldest of them was written, in milliseconds since the epoch, or `null`. */
  readonly oldestUnconfirmedAt: number | null;
  /** Whether some changes are unconfirmed while the copy is not persistent. */
  readonly atRisk: boolean;
  /** Whether this browser tab waits for the database's storage, which another tab of the app still holds, as a frozen tab in Safari does: this tab's calls, writes included, wait until that tab runs again, and none fails. Always `false` outside a browser (NOC-355). */
  readonly waitingForTab: boolean;
  /** The rich-text edits from the outbox in the page that this tab could not write and deleted since `nc.open`, with no content (RFC 0013, "When the page goes away: the outbox"; NOC-655). Always empty outside a browser. */
  readonly droppedEdits: readonly DroppedEdit[];
}

/** A rich-text edit that waited in the outbox in the page and could not be written. */
export interface DroppedEdit {
  readonly space: string;
  readonly collection: string;
  readonly id: string;
  readonly field: string;
  /** `clientIdTaken`: another writer held its client id; `refused`: the core refused it, with the error's `code`; `unreadable`: it could not be read. */
  readonly reason: "clientIdTaken" | "refused" | "unreadable";
  readonly code?: string;
}

/** The view's report: whether a rebuild runs, and how far it is, in frames of the log. */
export interface ViewStatus {
  readonly rebuild: { readonly folded: number; readonly total: number } | null;
}
