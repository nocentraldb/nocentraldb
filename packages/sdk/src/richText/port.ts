// The binding's port onto the bridge (NOC-461): `richText.open` leases a
// client id for one field and answers its state; the port then speaks
// `richText.pull`, `richText.write` and `richText.close` under the lease's
// handle, with its client id beside it (crates/nocentraldb/src/bridge/mod.rs).
// Once its page is shown again, the tab that owns the database runs a new
// worker (NOC-332), where a handle of the old one may name another
// binding: the client id keeps such a call from reaching it, and a binding
// opens again asking for its own client id (NOC-647). The worker, the wasm
// module and this code ship in one build, so the answers' shapes are the
// bridge's own.
import type { Opened, RichTextPort } from "./binding.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;

/** The field a binding opens on. */
export interface RichTextTarget {
  readonly space: string;
  readonly collection: string;
  readonly id: string;
  readonly field: string;
}

/** Leases a client id for `target` and answers what the binding opens with and its port. */
export const openRichText = async (
  ask: Ask,
  target: RichTextTarget,
  client?: number,
  avoid: readonly number[] = [],
): Promise<{ opened: Opened; port: RichTextPort; member?: string }> => {
  // `avoid`: the client ids an edit waits under in the outbox (NOC-655).
  const asked = {
    ...target,
    ...(client === undefined ? {} : { client }),
    ...(avoid.length === 0 ? {} : { avoid }),
  };
  const answer = (await ask("richText.open", asked)) as {
    lease: number;
    client: number;
    writable: boolean;
    readOnly?: Opened["readOnly"];
    state: Uint8Array;
    member?: string;
  };
  const { writable, readOnly, state } = answer;
  const lease = { lease: answer.lease, client: answer.client };
  const port: RichTextPort = {
    pull: async (stateVector) =>
      (await ask("richText.pull", { ...lease, stateVector })) as Uint8Array,
    write: async (update) => {
      await ask("richText.write", { ...lease, update });
    },
    close: async () => {
      await ask("richText.close", lease);
    },
  };
  const opened: Opened = { client: answer.client, state, writable };
  return {
    opened: readOnly === undefined ? opened : { ...opened, readOnly },
    port,
    ...(answer.member === undefined ? {} : { member: answer.member }),
  };
};
