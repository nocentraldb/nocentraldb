// What the tabs layer (tabs.ts) reaches the browser through: Web Locks, a
// BroadcastChannel, the worker and the page's visibility, which tests
// replace with fakes. Internal: the package's entry does not reach it.
import type { Core } from "./connect.ts";

/** What a tab reaches the others with; the browser's, or a test's fakes. */
export interface Platform {
  /** The Web Locks API, as `navigator.locks` gives it. */
  locks: {
    request(
      name: string,
      options: { ifAvailable?: boolean; signal?: AbortSignal },
      callback: (lock: unknown) => Promise<void> | void,
    ): Promise<unknown>;
    /** The origin's locks; answered once the lock manager took every step this tab asked for before, such as a release. */
    query?(): Promise<unknown>;
  };
  /** A channel to every other tab of the origin, as `new BroadcastChannel(name)`. */
  channel(name: string): {
    postMessage(message: unknown): void;
    onmessage: ((event: { data: unknown }) => void) | null;
    close(): void;
  };
  /** Starts the worker that runs the core. */
  startWorker(): Core;
  /** The page's visibility: hidden from `visibilitychange` or `pagehide`, visible again on `visibilitychange` or `pageshow`. Without it, the page counts as visible. */
  page?: {
    visible(): boolean;
    onVisibility(listener: (visible: boolean) => void): void;
  };
  /** How long a pairing call keeps a hidden page's database at most, in milliseconds (NOC-1071): PAIRING_HOLD, 10 minutes, unless a test shortens it. */
  pairingHold?: number;
}

/** The page's visibility for the tabs layer (NOC-332): hidden on `visibilitychange` or `pagehide`, visible again on `visibilitychange` or `pageshow`. */
export const browserPage = (): Platform["page"] => {
  if (typeof document === "undefined" || typeof window === "undefined")
    return undefined;
  const visible = () => document.visibilityState !== "hidden";
  return {
    visible,
    onVisibility: (listener) => {
      document.addEventListener("visibilitychange", () => listener(visible()));
      window.addEventListener("pagehide", () => listener(false));
      window.addEventListener("pageshow", () => listener(visible()));
    },
  };
};
