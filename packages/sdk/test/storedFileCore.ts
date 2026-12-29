// The fake core of the stored-file tests: it answers the worker bridge's
// protocol as the core would (crates/nocentraldb/src/bridge/files.rs), so
// storedFile.test.ts and storedFileHidden.test.ts share it.
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

export const model = nc.model({
  images: nc.collection({
    title: nc.string(),
    original: nc.file(),
  }),
});
export const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
export const SPACE = "0123456789abcdef0123456789abcdef";
export const OBJECT = "fedcba9876543210fedcba9876543210";
export const ID = "ab".repeat(32);
export const CORE_FILE = {
  $file: ID,
  space: SPACE,
  size: 5,
  type: "image/jpeg",
  name: "whiteboard.jpg",
};

export type Call = { call: string; args: Record<string, unknown> };

/** A fake core; `answers` overrides what a call answers. */
export const fake = (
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

export const opened = async (answers?: Parameters<typeof fake>[0]) => {
  const faked = fake(answers);
  const db = await connect(faked.core, { model, lock });
  const space = await db.spaces.get(SPACE);
  return { ...faked, db, space };
};
