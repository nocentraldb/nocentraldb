// space.references in the TypeScript SDK (RFC 0018, "An end that moves";
// Carsten, 2026-11-29, NOC-622 Q2 A, Q3), against a fake core that answers
// the worker bridge's protocol: `throughTraces()` gives each reference the
// space reads through a trace, as `{ collection, id, field, now: { space,
// id } }`, and `follow(stale)` sends the entries as they are and gives the
// write's `{ change, ids }`, the ids of the edges it replaced.
import { describe, expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  projects: nc.collection({ name: nc.string() }),
  tasks: nc.collection({ customer: nc.ref("projects") }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const SPACE = "0123456789abcdef0123456789abcdef";
const STALE = [
  {
    collection: "tasks",
    id: "11111111111111111111111111111111",
    field: "customer",
    now: {
      space: "22222222222222222222222222222222",
      id: "33333333333333333333333333333333",
    },
  },
];

type Request = { id: number; call: string; args: Record<string, unknown> };

const core = () => {
  const requests: Request[] = [];
  const answer = (request: Request): unknown => {
    switch (request.call) {
      case "spaces.create":
        return SPACE;
      case "references.throughTraces":
        return STALE;
      case "references.follow":
        return { change: "aa".repeat(32), ids: [] };
      default:
        return null;
    }
  };
  const fake: Core = {
    call: async (bytes) => {
      const request = decode(bytes) as Request;
      requests.push(request);
      return encode({ id: request.id, ok: answer(request) });
    },
    terminate: () => {},
    listen: () => {},
  };
  return { fake, requests };
};

describe("space.references", () => {
  test("throughTraces asks the core for the space's references and gives them", async () => {
    const { fake, requests } = core();
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();

    const stale = await space.references.throughTraces();

    expect(stale).toEqual(STALE);
    expect(requests.at(-1)).toMatchObject({
      call: "references.throughTraces",
      args: { space: SPACE },
    });
  });

  test("follow sends each entry's collection, id, field and now, and gives the write", async () => {
    const { fake, requests } = core();
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();
    const stale = await space.references.throughTraces();

    const written = await space.references.follow([
      { ...stale[0], extra: "not sent" } as (typeof stale)[number],
    ]);

    expect(written).toEqual({ change: "aa".repeat(32), ids: [] });
    expect(requests.at(-1)).toEqual(
      expect.objectContaining({
        call: "references.follow",
        args: { space: SPACE, stale: STALE },
      }),
    );
  });
});
