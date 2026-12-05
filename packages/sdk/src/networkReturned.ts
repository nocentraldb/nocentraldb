// The network returning, as a page sees it (NOC-757): the global's
// `online`, and the page becoming visible again, after which a browser
// may have dropped or throttled the connection. The core then ends a wait
// between two attempts to reach the relay after 0–1 s of jitter and
// starts the backoff over (crates/nocentraldb/src/sync/run.rs). Internal.

type Target = {
  addEventListener?(type: string, listener: () => void): void;
  removeEventListener?(type: string, listener: () => void): void;
};

/** Calls `hook` each time the network may have returned; answers what stops it. Without a page, it never calls. */
export const onNetworkReturned = (
  hook: () => Promise<unknown>,
): (() => void) => {
  const global = globalThis as Target & {
    document?: Target & { visibilityState: string };
  };
  const page = global.document;
  const call = () => {
    hook().catch(() => {});
  };
  const visible = () => {
    if (page?.visibilityState === "visible") call();
  };
  global.addEventListener?.("online", call);
  page?.addEventListener?.("visibilitychange", visible);
  return () => {
    global.removeEventListener?.("online", call);
    page?.removeEventListener?.("visibilitychange", visible);
  };
};
