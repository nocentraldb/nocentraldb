// A space's status (RFC 0009, "Sync and status"; NOC-176 slice 4): what
// `space.status.current()` gives and `space.status.subscribe` passes.
// connect.ts keeps it from the core's `space.status` answer and its
// `spaceStatus` events.

/** What a space holds that a read does not show, as `space.status.current()` gives it (RFC 0009, "Sync and status"). */
export interface SpaceStatus {
  /** This member's role, or `"removed"`; a removed member keeps reading its copy. */
  readonly role: "reader" | "writer" | "admin" | "removed";
  /** Whether the first pull reached the relay's head. */
  readonly initialSyncComplete: boolean;
  /** How many relay positions the member has heard of but not folded. */
  readonly behind: number;
  /** Dependencies the member does not hold, by change id. */
  readonly gaps: readonly string[];
  /** The parked changes and operations, per reason, such as `anotherModel`. */
  readonly parked: Readonly<Record<string, number>>;
  /** The highest version of the app's model that parked data needs; absent when none names one. An app that sees it above its own version can say that some data needs a newer version of the app. */
  readonly newestModel?: number;
  /** The rejected changes, per reason, such as `badSignature`. */
  readonly rejected: Readonly<Record<string, number>>;
  /** This member's changes in this space the relay refused, by change id and RFC 0007 code. A new space's genesis whose admission failed gives the reason instead of `not_allowed`: `admission_failed` when the `admission` function throws, `admission_invalid` when its text is no admission, `admission_refused` when the relay does not take it (RFC 0015, "In the SDK"; NOC-984). */
  readonly refused: readonly {
    readonly change: string;
    readonly code: string;
  }[];
  /** Grants a concurrent removal of their member capped, by change id. */
  readonly lostGrants: readonly string[];
  /** Changes of members that wrote two changes under one sequence, by change id. */
  readonly equivocations: readonly string[];
  /** Whether members write under a key generation a removed member may hold. */
  readonly exposed: boolean;
  /** Whether this member waits for its key envelope. */
  readonly waitingForKey: boolean;
  /** The fingerprints of accounts whose person-key records failed their checks. */
  readonly badPersonKeyRecords: readonly string[];
  /** How many person keys of this space this device does not hold, though no erasure destroyed or erases them; personal values sealed under them read as unset until it does (NOC-547). `0` when every personal value can be read. */
  readonly missingPersonKeys: number;
  /** The erasures of this space that are still provisional; an app must show them. */
  readonly provisionalErasures: readonly ProvisionalErasure[];
  /** Whether this member is the space's only member. Recovery restores the account, not its spaces, so losing this device loses the space; an app that must not lose it adds a second member, another person or an agent (RFC 0010, "What it restores"). */
  readonly onlyMember: boolean;
  /** How many stored files a write set in this space that the relay has not committed yet. Such a file goes up before the change that names it; when the relay refuses it, the change goes up anyway, the file waits and is tried again on the space's next push, and other members read it as `"waiting"` until then (RFC 0022, "On a member"). */
  readonly filesWaiting: number;
  /** Whether the relay refused the space's last file upload for the quota, `file_quota` (RFC 0015, "Stored file bytes"). */
  readonly fileQuota: boolean;
}

/** A provisional erasure in a space with one account (RFC 0008, "A provisional erasure in a space with one account"). */
interface ProvisionalErasure {
  /** The shred, by change id. */
  readonly change: string;
  /** How long ago this device first held the shred, in milliseconds. */
  readonly age: number;
  /** Whether this device may take the erasure back. */
  readonly canUndo: boolean;
  /** The member that performed it. */
  readonly performer: string;
  /** The notice `erasurePending`. */
  readonly notice: { readonly code: string; readonly text: string };
}
