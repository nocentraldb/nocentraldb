// A stored file in the TypeScript SDK (RFC 0009, "Files", "Field operations
// per field type"; RFC 0022, "On a member"; NOC-853, part 1): `nc.file()`
// locks as `ncdb/file`, reads as an `NcStoredFile` `{ id, name?, type,
// size }`, and a write takes one the SDK gave out, sent as `{ $file, space
// }`, so the file's key never reaches the page. `space.files` and
// `db.files` speak the bridge's `files.*` calls. Against a fake core that
// answers the worker bridge's protocol; the bridge's own tests show what
// the core does (crates/nocentraldb/src/bridge/tests/stored_files.rs).
import { describe, expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import {
  type NcFileEvent,
  type NcFileState,
  type NcStoredFile,
  nc,
} from "../src/index.ts";

const DESCRIBE = Symbol.for("nocentraldb.model.describe");
const draft = (model: object): unknown =>
  (model as Record<symbol, () => unknown>)[DESCRIBE]?.();

const model = nc.model({
  images: nc.collection({
    title: nc.string(),
    original: nc.file(),
  }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const SPACE = "0123456789abcdef0123456789abcdef";
const OBJECT = "fedcba9876543210fedcba9876543210";
const ID = "ab".repeat(32);
const CORE_FILE = {
  $file: ID,
  space: SPACE,
  size: 5,
  type: "image/jpeg",
  name: "whiteboard.jpg",
};

type Call = { call: string; args: Record<string, unknown> };

/** A fake core; `answers` overrides what a call answers. */
const fake = (
  answers: Record<string, (args: Call["args"]) => unknown> = {},
) => {
  const calls: Call[] = [];
  let listener: ((bytes: Uint8Array) => void) | undefined;
  let next = 0;
  const chunks = [new Uint8Array([1, 2]), new Uint8Array([3, 4, 5])];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      const given = answers[call];
      if (given !== undefined) {
        try {
          return encode({ id, ok: given(args) as never });
        } catch (error) {
          const { code, message } = error as { code: string; message: string };
          return encode({ id, error: { code, message } });
        }
      }
      switch (call) {
        case "spaces.get":
        case "spaces.create":
          return encode({ id, ok: SPACE });
        case "files.add":
          return encode({ id, ok: CORE_FILE });
        case "files.addBegin":
          return encode({ id, ok: 1 });
        case "write":
          return encode({ id, ok: { change: "c".repeat(64), ids: [OBJECT] } });
        case "get":
          return encode({
            id,
            ok: {
              $id: OBJECT,
              $space: SPACE,
              $deleted: false,
              fields: { title: "board", original: CORE_FILE },
            },
          });
        case "files.open":
          return encode({ id, ok: { state: "here", size: 5 } });
        case "files.read":
          return encode({ id, ok: new Uint8Array([1, 2, 3, 4, 5]) });
        case "files.readerOpen":
        case "files.saveOpen":
          next = 0;
          return encode({ id, ok: 7 });
        case "files.readerNext": {
          const chunk = chunks[next];
          next += 1;
          return encode({ id, ok: chunk ?? null });
        }
        case "files.info":
          return encode({
            id,
            ok: { size: 5, local: true, lastOpened: 1_700_000_000_000 },
          });
        case "files.localSize":
          return encode({ id, ok: 4096 });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: (given) => {
      listener = given;
    },
  };
  const send = (event: Record<string, unknown>) => listener?.(encode(event));
  return { core, calls, send };
};

const opened = async (answers?: Parameters<typeof fake>[0]) => {
  const faked = fake(answers);
  const db = await connect(faked.core, { model, lock });
  const space = await db.spaces.get(SPACE);
  return { ...faked, db, space };
};

describe("nc.file() in the schema", () => {
  test("locks as ncdb/file without inline", () => {
    const drafted = draft(model) as {
      collections: Record<string, { fields: Record<string, unknown> }>;
    };
    expect(drafted.collections.images?.fields.original).toEqual({
      type: "ncdb/file",
      rule: 1,
    });
  });

  test("reads as an NcStoredFile", () => {
    type Read = nc.Infer<typeof model.images>;
    expectTypeOf<Read["original"]>().toEqualTypeOf<NcStoredFile | undefined>();
  });
});

describe("a stored file in writes and reads", () => {
  test("add returns the file, a write sends it as { $file, space }, and a read gives it back", async () => {
    const { db, space, calls } = await opened();
    const file = await space.files.add(new Uint8Array([1, 2, 3, 4, 5]), {
      name: "whiteboard.jpg",
      type: "image/jpeg",
    });
    expect(file).toEqual({
      id: ID,
      name: "whiteboard.jpg",
      type: "image/jpeg",
      size: 5,
    });
    expect(Object.isFrozen(file)).toBe(true);
    expect(calls.at(-1)).toEqual({
      call: "files.add",
      args: {
        space: SPACE,
        bytes: new Uint8Array([1, 2, 3, 4, 5]),
        name: "whiteboard.jpg",
        type: "image/jpeg",
      },
    });

    await space.create(model.images, { title: "board", original: file });
    const write = calls.find((c) => c.call === "write");
    const ops = write?.args.ops as { values: Record<string, unknown> }[];
    expect(ops[0]?.values.original).toEqual({ $file: ID, space: SPACE });

    const read = await space.get(model.images, OBJECT);
    expect(read?.original).toEqual(file);
    // What a read gave writes as what add returned.
    await space.update(model.images, OBJECT, { original: read?.original });
    const update = calls.filter((c) => c.call === "write").at(-1);
    const updated = update?.args.ops as { values: Record<string, unknown> }[];
    expect(updated[0]?.values.original).toEqual({ $file: ID, space: SPACE });
    await db.close();
  });

  test("a value the SDK did not give out is refused before the core", async () => {
    const { db, space, calls } = await opened();
    const forged = { id: ID, type: "image/jpeg", size: 5 };
    await expect(
      space.create(model.images, { original: forged as NcStoredFile }),
    ).rejects.toMatchObject({ code: "invalidValue" });
    await expect(space.files.open(forged)).rejects.toMatchObject({
      code: "invalidValue",
    });
    expect(calls.some((c) => c.call === "write")).toBe(false);
    await db.close();
  });

  test("a Blob is added part by part", async () => {
    const { db, space, calls } = await opened();
    const blob = new Blob([new Uint8Array(2 * 1024 * 1024 + 10)]);
    await space.files.add(blob, { type: "image/png" });
    const parts = calls.filter((c) => c.call === "files.addPart");
    expect(parts.map((c) => (c.args.bytes as Uint8Array).length)).toEqual([
      1024 * 1024,
      1024 * 1024,
      10,
    ]);
    expect(calls.at(-1)).toEqual({
      call: "files.add",
      args: { space: SPACE, adding: 1, type: "image/png" },
    });
    await db.close();
  });
});

describe("space.files", () => {
  test("open answers the state and the bytes, as a Uint8Array, a Blob and a stream", async () => {
    const { db, space } = await opened();
    const file = await space.files.add(new Uint8Array(5));
    const opened_ = await space.files.open(file);
    expect(opened_.state).toBe("here");
    expect(opened_.size).toBe(5);
    expectTypeOf(opened_.state).toEqualTypeOf<NcFileState>();
    expect(await opened_.bytes()).toEqual(new Uint8Array([1, 2, 3, 4, 5]));
    const blob = await opened_.blob();
    expect(blob.type).toBe("image/jpeg");
    expect(new Uint8Array(await blob.arrayBuffer())).toEqual(
      new Uint8Array([1, 2, 3, 4, 5]),
    );
    const streamed: number[] = [];
    for await (const chunk of opened_.stream()) streamed.push(...chunk);
    expect(streamed).toEqual([1, 2, 3, 4, 5]);
    await db.close();
  });

  test("a fetching file gives its bytes so far, a damaged one its author", async () => {
    const states = [
      { state: "fetching", size: 5, received: 2 },
      { state: "damaged", size: 5, author: "cd".repeat(32) },
    ];
    const { db, space } = await opened({
      "files.open": () => states.shift(),
    });
    const file = await space.files.add(new Uint8Array(5));
    expect(await space.files.open(file)).toMatchObject({
      state: "fetching",
      received: 2,
    });
    expect(await space.files.open(file)).toMatchObject({
      state: "damaged",
      author: "cd".repeat(32),
    });
    await db.close();
  });

  test("keep, release and info speak the core's calls", async () => {
    const { db, space, calls } = await opened();
    const file = await space.files.add(new Uint8Array(5));
    await space.files.keep(file);
    await space.files.release(file);
    expect(await space.files.info(file)).toEqual({
      size: 5,
      local: true,
      lastOpened: new Date(1_700_000_000_000),
    });
    expect(
      calls
        .filter((c) => c.call.startsWith("files.") && c.call !== "files.add")
        .map((c) => [c.call, c.args]),
    ).toEqual([
      ["files.keep", { space: SPACE, file: { $file: ID, space: SPACE } }],
      ["files.release", { space: SPACE, file: { $file: ID, space: SPACE } }],
      ["files.info", { space: SPACE, file: { $file: ID, space: SPACE } }],
    ]);
    await db.close();
  });

  test("save writes each chunk into the sink and closes it", async () => {
    const { db, space } = await opened();
    const file = await space.files.add(new Uint8Array(5));
    const written: number[] = [];
    let closed = false;
    const sink = new WritableStream<Uint8Array>({
      write: (chunk) => void written.push(...chunk),
      close: () => {
        closed = true;
      },
    });
    await space.files.save(file, sink);
    expect(written).toEqual([1, 2, 3, 4, 5]);
    expect(closed).toBe(true);
    await db.close();
  });

  test("a save that breaks aborts the sink after the chunks before and throws", async () => {
    let next = 0;
    const { db, space } = await opened({
      "files.readerNext": () => {
        next += 1;
        if (next === 1) return new Uint8Array([9]);
        throw { code: "unavailable", message: "the download broke" };
      },
    });
    const file = await space.files.add(new Uint8Array(5));
    const written: number[] = [];
    let aborted = false;
    const sink = new WritableStream<Uint8Array>({
      write: (chunk) => void written.push(...chunk),
      abort: () => {
        aborted = true;
      },
    });
    await expect(space.files.save(file, sink)).rejects.toMatchObject({
      code: "unavailable",
    });
    expect(written).toEqual([9]);
    expect(aborted).toBe(true);
    await db.close();
  });

  test("subscribe follows one file's state until stopped, and again after another tab took over", async () => {
    const { db, space, calls, send } = await opened();
    const file = await space.files.add(new Uint8Array(5));
    const seen: NcFileState[] = [];
    const stop = space.files.subscribe(file, (state) => seen.push(state));
    const state = (name: string) =>
      send({
        event: "fileState",
        space: SPACE,
        file: ID,
        state: { state: name, size: 5 },
      });
    state("remote");
    state("here");
    expect(seen).toEqual(["remote", "here"]);
    send({ event: "reopened", sync: {} });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(calls.filter((c) => c.call === "files.subscribe")).toHaveLength(2);
    stop();
    state("remote");
    expect(seen).toEqual(["remote", "here"]);
    expect(calls.at(-1)?.call).toBe("files.unsubscribe");
    await db.close();
  });
});

describe("db.files", () => {
  test("localSize and subscribe report the database's files and loads", async () => {
    const { db, calls, send } = await opened();
    expect(await db.files.localSize()).toBe(4096);
    const loads: NcFileEvent[] = [];
    db.files.subscribe((event) => loads.push(event));
    expect(calls.at(-1)?.call).toBe("files.follow");
    send({
      event: "fileLoaded",
      space: SPACE,
      file: CORE_FILE,
      state: { state: "here", size: 5 },
    });
    expect(loads).toEqual([
      {
        space: SPACE,
        file: {
          id: ID,
          name: "whiteboard.jpg",
          type: "image/jpeg",
          size: 5,
        },
        state: "here",
      },
    ]);
    // The file a load reports writes as any other.
    const space = await db.spaces.get(SPACE);
    await space.update(model.images, OBJECT, { original: loads[0]?.file });
    await db.close();
  });
});

describe("calls that wait answer later", () => {
  test("keep resolves with its fileLater event, and fails with an error one", async () => {
    let n = 0;
    const { db, space, send } = await opened({
      "files.keep": () => {
        n += 1;
        return { later: n };
      },
    });
    const file = await space.files.add(new Uint8Array(5));
    const kept = space.files.keep(file);
    await new Promise((resolve) => setTimeout(resolve, 0));
    send({ event: "fileLater", later: 1, ok: null });
    await expect(kept).resolves.toBeUndefined();
    const refused = space.files.keep(file);
    await new Promise((resolve) => setTimeout(resolve, 0));
    send({
      event: "fileLater",
      later: 2,
      error: { code: "unavailable", message: "no relay" },
    });
    await expect(refused).rejects.toMatchObject({ code: "unavailable" });
    await db.close();
  });

  test("a save takes a chunk that comes later", async () => {
    let next = 0;
    const { db, space, send } = await opened({
      "files.readerNext": () => {
        next += 1;
        if (next === 1) return { later: 1 };
        return null;
      },
    });
    const file = await space.files.add(new Uint8Array(5));
    const written: number[] = [];
    const sink = new WritableStream<Uint8Array>({
      write: (chunk) => void written.push(...chunk),
    });
    const saved = space.files.save(file, sink);
    await new Promise((resolve) => setTimeout(resolve, 0));
    send({ event: "fileLater", later: 1, ok: new Uint8Array([8, 9]) });
    await saved;
    expect(written).toEqual([8, 9]);
    await db.close();
  });
});

describe("a Blob added in parts", () => {
  test("names its size first", async () => {
    const { db, space, calls } = await opened();
    await space.files.add(new Blob([new Uint8Array(10)]));
    expect(calls.find((c) => c.call === "files.addBegin")?.args).toEqual({
      space: SPACE,
      size: 10,
    });
    await db.close();
  });

  test("whose read fails is given up in the core", async () => {
    const { db, space, calls } = await opened();
    const broken = new Blob([new Uint8Array(10)]);
    broken.slice = () => {
      throw new Error("the file went away");
    };
    await expect(space.files.add(broken)).rejects.toThrow("the file went away");
    expect(calls.at(-1)).toEqual({
      call: "files.addAbort",
      args: { adding: 1 },
    });
    await db.close();
  });
});

describe("another tab takes the database over", () => {
  test("a keep that waits is asked again of the new core, and no old result settles a new call", async () => {
    const { db, space, calls, send } = await opened({
      // Each core counts its later calls from 1.
      "files.keep": () => ({ later: 1 }),
    });
    const file = await space.files.add(new Uint8Array(5));
    let settled = false;
    const kept = space.files.keep(file).then(() => {
      settled = true;
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    send({ event: "reopened", sync: {} });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(calls.filter((c) => c.call === "files.keep")).toHaveLength(2);
    expect(settled).toBe(false);
    send({ event: "fileLater", later: 1, ok: null });
    await kept;
    expect(settled).toBe(true);
    await db.close();
  });

  test("a save whose chunk waits fails with unavailable and aborts its sink", async () => {
    const { db, space, send } = await opened({
      "files.readerNext": () => ({ later: 1 }),
    });
    const file = await space.files.add(new Uint8Array(5));
    let aborted = false;
    const sink = new WritableStream<Uint8Array>({
      abort: () => {
        aborted = true;
      },
    });
    const saved = space.files.save(file, sink);
    await new Promise((resolve) => setTimeout(resolve, 0));
    send({ event: "reopened", sync: {} });
    await expect(saved).rejects.toMatchObject({ code: "unavailable" });
    expect(aborted).toBe(true);
    // A late result of the old core settles nothing.
    send({ event: "fileLater", later: 1, ok: new Uint8Array([1]) });
    await db.close();
  });
});

describe("handles of an old core after a takeover", () => {
  test("a save between two chunks fails with unavailable and aborts its sink", async () => {
    let next = 0;
    const { db, space, send } = await opened({
      "files.readerNext": () => {
        next += 1;
        if (next === 1) return new Uint8Array([1]);
        // Another tab took over; the new core knows no such reader.
        send({ event: "reopened", sync: {} });
        throw { code: "invalidValue", message: "no file reader is open" };
      },
    });
    const file = await space.files.add(new Uint8Array(5));
    let aborted = false;
    const sink = new WritableStream<Uint8Array>({
      abort: () => {
        aborted = true;
      },
    });
    await expect(space.files.save(file, sink)).rejects.toMatchObject({
      code: "unavailable",
      message: expect.stringContaining("another tab took the database over"),
    });
    expect(aborted).toBe(true);
    await db.close();
  });

  test("a Blob's addition begins again from the Blob in the new core", async () => {
    let parts = 0;
    const { db, space, calls, send } = await opened({
      "files.addPart": () => {
        parts += 1;
        if (parts === 1) {
          send({ event: "reopened", sync: {} });
          throw { code: "invalidValue", message: "no file addition is open" };
        }
        return null;
      },
    });
    const file = await space.files.add(new Blob([new Uint8Array(10)]));
    expect(file.id).toBe(ID);
    expect(calls.filter((c) => c.call === "files.addBegin")).toHaveLength(2);
    expect(calls.filter((c) => c.call === "files.addPart")).toHaveLength(2);
    expect(calls.some((c) => c.call === "files.addAbort")).toBe(false);
    await db.close();
  });
});

describe("a keep that waits in a hidden page", () => {
  test("is asked again only once the page is visible", async () => {
    const listeners: (() => void)[] = [];
    const page = {
      visibilityState: "hidden",
      addEventListener: (_: string, listener: () => void) =>
        listeners.push(listener),
      removeEventListener: (_: string, listener: () => void) => {
        listeners.splice(listeners.indexOf(listener), 1);
      },
    };
    (globalThis as { document?: unknown }).document = page;
    try {
      const { db, space, calls, send } = await opened({
        "files.keep": () => ({ later: 1 }),
      });
      const file = await space.files.add(new Uint8Array(5));
      const kept = space.files.keep(file);
      await new Promise((resolve) => setTimeout(resolve, 0));
      // Hidden: a takeover asks nothing, so a hidden tab never takes the
      // database over just to ask again.
      send({ event: "reopened", sync: {} });
      send({ event: "reopened", sync: {} });
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(calls.filter((c) => c.call === "files.keep")).toHaveLength(1);
      page.visibilityState = "visible";
      for (const listener of [...listeners]) listener();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(calls.filter((c) => c.call === "files.keep")).toHaveLength(2);
      send({ event: "fileLater", later: 1, ok: null });
      await kept;
      await db.close();
    } finally {
      delete (globalThis as { document?: unknown }).document;
    }
  });
});

describe("a first call that a takeover runs in the new core", () => {
  test("a save whose saveOpen is answered after reopened goes through", async () => {
    let next = 0;
    const { db, space, send } = await opened({
      "files.saveOpen": () => {
        // This tab took the database over to send the call.
        send({ event: "reopened", sync: {} });
        return 7;
      },
      "files.readerNext": () => {
        next += 1;
        return next === 1 ? new Uint8Array([4, 2]) : null;
      },
    });
    const file = await space.files.add(new Uint8Array(5));
    const written: number[] = [];
    const sink = new WritableStream<Uint8Array>({
      write: (chunk) => void written.push(...chunk),
    });
    await space.files.save(file, sink);
    expect(written).toEqual([4, 2]);
    await db.close();
  });

  test("an addition whose addBegin is answered after reopened is not begun again", async () => {
    const events: { send?: (event: Record<string, unknown>) => void } = {};
    let begun = 0;
    const { db, space, calls, send } = await opened({
      "files.addBegin": () => {
        begun += 1;
        // Bounds the test: an SDK that begins again on every answer would
        // loop for good.
        if (begun > 3) throw { code: "invalidValue", message: "begun again" };
        events.send?.({ event: "reopened", sync: {} });
        return 1;
      },
    });
    events.send = send;
    await space.files.add(new Blob([new Uint8Array(10)]));
    expect(calls.filter((c) => c.call === "files.addBegin")).toHaveLength(1);
    await db.close();
  });
});
