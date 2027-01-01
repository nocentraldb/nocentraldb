// `space.richText(collection, id, field)` (RFC 0013, "An editor: the
// binding"; NOC-461): it opens a binding on the field through the bridge,
// with the field's vocabulary from the lock (NOC-553), and pulls what the
// core folded after each fold of the object. A core without rich text
// answers `notSupported` (Carsten, 2026-11-27, NOC-538, Q5). The binding,
// which needs Yjs, is loaded only here (Carsten, 2026-11-27, NOC-564).
//
// Once its page is shown again, the tab that owns the database runs a new
// worker (NOC-332), and the old one gave every lease back. On `reopened`,
// an open binding opens its lease again, asking for its own client id,
// pulls what it missed, and writes again a call the new worker refused
// meanwhile, under the new lease (NOC-647).
//
// When the page is hidden, the binding writes what is still unwritten
// through the core's hide hook, which the tab calls before it gives the
// database up and whose write it waits for: a page that goes away for
// good, by a reload, a closed tab or a navigation, runs no later worker
// that could write it (NOC-648). The browser can end the worker with the
// page before that write commits, so the hook first puts every edit the
// core has not answered into the binding's entry of the outbox in the page,
// synchronously, and the answer deletes it. The binding holds the entry's
// Web Lock while it is open; before it leases a client id, it replays the
// field's entries whose lock is free and avoids the client ids of the held
// ones (RFC 0013, "When the page goes away: the outbox"; NOC-655).

import type { Vocabulary } from "../editor.ts";
import { NcError } from "../error.ts";
import { onPageShown, pageVisible } from "../pageHidden.ts";
import * as texts from "../texts.ts";
import type { Binding, RichTextPort } from "./binding.ts";
import { openRichText } from "./port.ts";
import type { Outbox } from "./replay.ts";

type Ask = (call: string, args: Record<string, unknown>) => Promise<unknown>;
type Change = {
  readonly space: string;
  readonly collection: string;
  readonly ids: readonly string[];
};

/** The vocabulary of `field` of `collection` in `lock`: empty when it declares none (NOC-558). */
export const vocabularyOf = (
  lock: unknown,
  collection: string,
  field: string,
): Vocabulary => {
  const declared = (
    lock as {
      collections?: Record<
        string,
        { fields?: Record<string, { vocabulary?: Partial<Vocabulary> }> }
      >;
    }
  )?.collections?.[collection]?.fields?.[field]?.vocabulary;
  return { nodes: declared?.nodes ?? [], marks: declared?.marks ?? [] };
};

/** The space's `richText`. */
export const richTextOf =
  (
    ask: Ask,
    space: string,
    nameOf: (collection: object) => string,
    lock: unknown,
    supported: () => boolean,
    onChange: (listener: (change: Change) => void) => () => void,
    onReopened: (listener: () => void) => () => void,
    onHide: (hook: () => Promise<unknown>) => () => void,
    onGaveUp: (listener: () => void) => () => void,
    outbox: Outbox,
    replayed: () => Promise<void>,
  ) =>
  async (collection: object, id: string, field: string): Promise<Binding> => {
    if (!supported()) {
      throw new NcError("notSupported", texts.RICH_TEXT_NOT_SUPPORTED);
    }
    const name = nameOf(collection);
    // Only rich text needs Yjs, the app's own, an optional peer of the
    // SDK: the binding is loaded when the first one opens, so the rest of
    // the SDK loads without it (Carsten, 2026-11-27, NOC-564).
    const { bind } = await import("./binding.ts");
    const target = { space, collection: name, id, field };
    await replayed();
    const { opened, port, member } = await openRichText(
      ask,
      target,
      undefined,
      await outbox.replayField(target),
    );
    // The entry's Web Lock of each client id this binding wrote under.
    const releases = [outbox.hold(target, opened.client)];
    const clients = new Set([opened.client]);
    const vocabulary = vocabularyOf(lock, name, field);
    let stop = () => {};
    // The lease's port, which a reopened database renews.
    let current = port;
    let renewals = 0;
    let renewing: Promise<void> = Promise.resolve();
    // Whether a renewal runs, whether the tab gave the database up while
    // it ran, and whether the lease went with a core that a hidden page
    // left and was renewed not yet (NOC-1073).
    let running = false;
    let lostWhileRunning = false;
    let stale = false;
    /** Runs `call` on the current port; one that fails as the lease is renewed runs again under the new one. */
    const leased = async <T>(call: (port: RichTextPort) => Promise<T>) => {
      for (;;) {
        if (stale) renew();
        await renewing;
        const at = renewals;
        try {
          return await call(current);
        } catch (error) {
          if (renewals === at) throw error;
        }
      }
    };
    const body = bind(
      opened,
      {
        pull: (stateVector) => leased((port) => port.pull(stateVector)),
        write: (update) => leased((port) => port.write(update)),
        close: async () => {
          stop();
          try {
            // A stale lease went with the core that held it.
            if (!stale) await leased((port) => port.close());
          } finally {
            for (const release of releases) release();
          }
        },
      },
      () => {},
      // Until an editor declares its names, placeholders included, the
      // guard knows the vocabulary's.
      { vocabulary, known: () => vocabulary },
    );
    // The page hidden, the binding writes at once (RFC 0013, "An editor:
    // the binding"), before the tab gives the database up (NOC-648).
    const stopHidden = onHide(() => {
      const update = body.unanswered();
      if (update !== undefined && member !== undefined) {
        // When the browser refuses it, the entry written before stays.
        outbox.keep(target, body.doc.clientID, member, update);
      }
      return body.hidden();
    });
    const stopAnswered = body.onAnswered(() => {
      for (const client of clients) outbox.forget(target, client);
    });
    const stopChanges = onChange((change) => {
      if (
        change.space === space &&
        change.collection === name &&
        change.ids.includes(id)
      ) {
        body.folded().catch(() => {});
      }
    });
    // While the lease is stale, the page's show renews it.
    let stopShown = () => {};
    /** Opens the lease again on the database's current core, pulls what it missed, and writes again what the old one refused. */
    const renew = () => {
      stale = false;
      stopShown();
      stopShown = () => {};
      running = true;
      renewals += 1;
      renewing = (async () => {
        try {
          await replayed();
          const own = body.doc.clientID;
          const avoid = await outbox.replayField(target, [own]);
          const again = await openRichText(ask, target, own, avoid);
          current = again.port;
          if (!clients.has(again.opened.client)) {
            clients.add(again.opened.client);
            releases.push(outbox.hold(target, again.opened.client));
          }
          body.leased(again.opened.client);
        } catch {
          // The lease could not be opened again: the calls fail as before.
        } finally {
          running = false;
        }
        if (lostWhileRunning) {
          lostWhileRunning = false;
          lost();
        }
      })();
      void renewing.then(() => body.folded().catch(() => {}));
    };
    // The lease is gone: on a new core, the binding opens it again at
    // once, unless the page is hidden and nothing it wrote waits for an
    // answer. A hidden tab takes the database over for each of its calls,
    // and a renewal is a call, which would take it over again: the lease
    // is then stale, and renewed before the binding's next call or once
    // the page is shown (NOC-1073).
    function lost() {
      if (!pageVisible() && body.unanswered() === undefined) {
        renewals += 1;
        if (!stale) {
          stale = true;
          stopShown = onPageShown(() => {
            if (stale) renew();
          });
        }
        return;
      }
      renew();
    }
    // A hidden page's renewal takes the database over itself, and its
    // call runs in the new core: that `reopened` leaves it as it is.
    const stopReopened = onReopened(() => {
      if (running && !pageVisible()) return;
      lost();
    });
    // The tab gave the database up, and with it the lease, also when the
    // next owner opens it without a takeover, which says nothing here.
    // While a renewal runs, its answer came from the core that went: the
    // lease is gone once it ends.
    const stopGaveUp = onGaveUp(() => {
      if (running) lostWhileRunning = true;
      else lost();
    });
    stop = () => {
      stopShown();
      stopGaveUp();
      stopChanges();
      stopReopened();
      stopHidden();
      stopAnswered();
    };
    return body;
  };
