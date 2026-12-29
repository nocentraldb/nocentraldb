// A hidden page and another tab's takeovers (RFC 0009, "Files"; NOC-853):
// a Blob's addition that a takeover ends while the page is hidden begins
// again only once the page is visible, so a hidden tab does not take the
// database back just to go on adding; and after a takeover a followed
// file's listener hears its state only when it differs from the last one
// it heard. Against the fake core of storedFileCore.ts.
import { afterEach, describe, expect, test } from "vitest";
import { type NcFileState, nc } from "../src/index.ts";
import { ID, openedWith, SPACE } from "./storedFileCore.ts";

const opened = openedWith(
  nc.model({ images: nc.collection({ original: nc.file() }) }),
);

/** A page whose visibility the test sets; `show` makes it visible. */
const page = () => {
  const listeners: (() => void)[] = [];
  const document = {
    visibilityState: "visible",
    addEventListener: (_: string, listener: () => void) =>
      listeners.push(listener),
    removeEventListener: (_: string, listener: () => void) => {
      listeners.splice(listeners.indexOf(listener), 1);
    },
  };
  (globalThis as { document?: unknown }).document = document;
  return {
    hide: () => {
      document.visibilityState = "hidden";
    },
    hidden: () => document.visibilityState === "hidden",
    show: () => {
      document.visibilityState = "visible";
      for (const listener of [...listeners]) listener();
    },
  };
};

afterEach(() => {
  delete (globalThis as { document?: unknown }).document;
});

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("a Blob added while the page is hidden", () => {
  test("whose addition a takeover ends begins again only once the page is visible", async () => {
    const shown = page();
    let parts = 0;
    let takeovers = 0;
    const { db, space, calls, send } = await opened({
      "files.addPart": () => {
        parts += 1;
        if (parts === 1) {
          // The user leaves the page after the first part.
          shown.hide();
          return null;
        }
        // Each call a hidden tab sends takes the database back, and the
        // visible tab takes it over again; bounded, so the test ends.
        if (shown.hidden() && takeovers < 5) {
          takeovers += 1;
          send({ event: "reopened", sync: {} });
          throw { code: "invalidValue", message: "no file addition is open" };
        }
        return null;
      },
    });
    const adding = space.files.add(new Blob([new Uint8Array(3 * 1024 * 1024)]));
    await tick();
    await tick();
    expect(takeovers).toBe(1);
    expect(calls.filter((c) => c.call === "files.addBegin")).toHaveLength(1);
    shown.show();
    const file = await adding;
    expect(file.id).toBe(ID);
    expect(takeovers).toBe(1);
    expect(calls.filter((c) => c.call === "files.addBegin")).toHaveLength(2);
    expect(calls.some((c) => c.call === "files.addAbort")).toBe(false);
    await db.close();
  });

  test("whose addition waits for the page ends with closed when the database closes", async () => {
    const shown = page();
    let parts = 0;
    const { db, space, send } = await opened({
      "files.addPart": () => {
        parts += 1;
        shown.hide();
        if (parts === 1) return null;
        send({ event: "reopened", sync: {} });
        throw { code: "invalidValue", message: "no file addition is open" };
      },
    });
    const adding = space.files.add(new Blob([new Uint8Array(3 * 1024 * 1024)]));
    await tick();
    await tick();
    await db.close();
    await expect(adding).rejects.toMatchObject({ code: "closed" });
  });
});

describe("a followed file after a takeover", () => {
  test("gives a listener its state only when it differs from the last one it heard", async () => {
    const { db, space, send } = await opened();
    const file = await space.files.add(new Uint8Array(5));
    const seen: NcFileState[] = [];
    space.files.subscribe(file, (state) => seen.push(state));
    const state = (name: string) =>
      send({
        event: "fileState",
        space: SPACE,
        file: ID,
        state: { state: name, size: 5 },
      });
    state("here");
    send({ event: "reopened", sync: {} });
    await tick();
    // The new core answers the subscribe with the state it has: unchanged.
    state("here");
    expect(seen).toEqual(["here"]);
    state("remote");
    expect(seen).toEqual(["here", "remote"]);
    await db.close();
  });
});
