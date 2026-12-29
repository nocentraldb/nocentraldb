// The page's `visibilitychange` to hidden, for a core that takes no hide
// hooks, such as a worker started without the tabs layer (connect.ts). A
// browser tab's core calls its hooks itself, before it gives the database
// up (tabs.ts, NOC-648). Internal.

/** Calls `hook` each time the page turns hidden; answers what stops it. Without a document, it never calls. */
export const onPageHidden = (hook: () => Promise<unknown>): (() => void) => {
  const page = (
    globalThis as {
      document?: {
        visibilityState: string;
        addEventListener(type: string, listener: () => void): void;
        removeEventListener(type: string, listener: () => void): void;
      };
    }
  ).document;
  const hidden = () => {
    if (page?.visibilityState === "hidden") hook().catch(() => {});
  };
  page?.addEventListener("visibilitychange", hidden);
  return () => page?.removeEventListener("visibilitychange", hidden);
};

const documentOf = () =>
  (
    globalThis as {
      document?: {
        visibilityState: string;
        addEventListener(type: string, listener: () => void): void;
        removeEventListener(type: string, listener: () => void): void;
      };
    }
  ).document;

/** Whether the page is visible; without a document, it is. */
export const pageVisible = (): boolean =>
  documentOf()?.visibilityState !== "hidden";

/** Calls `listener` each time the page turns visible; answers what stops it. Without a document, it never calls. */
export const onPageShown = (listener: () => void): (() => void) => {
  const page = documentOf();
  const shown = () => {
    if (page?.visibilityState === "visible") listener();
  };
  page?.addEventListener("visibilitychange", shown);
  return () => page?.removeEventListener("visibilitychange", shown);
};
