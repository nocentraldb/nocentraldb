// Writing an edge in the TypeScript SDK (RFC 0018, R1, "Unique per pair";
// NOC-569), against a fake core that answers the worker bridge's protocol.
// An edge's id derives from its ends, and the core derives it: the SDK
// sends the create of an edge without an id, and `space.create` gives the
// id the core answers in `ids`. `tx.create` returns an id at once, which
// it cannot know for an edge, so inside `space.write` the create of an
// edge is refused with `notSupported` until the owner decides what it
// returns (NOC-620). Every other collection keeps its id drawn on the device.
import { describe, expect, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const model = nc.model({
  projects: nc.collection({ name: nc.string() }),
  areas: nc.collection({ name: nc.string() }),
  projectAreas: nc.edge(
    { project: "projects", area: "areas" },
    { note: nc.string() },
  ),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const SPACE = "0123456789abcdef0123456789abcdef";
const EDGE = "fedcba9876543210fedcba9876543210";
const PROJECT = "11111111111111111111111111111111";
const AREA = "22222222222222222222222222222222";

type Request = { id: number; call: string; args: Record<string, unknown> };

const core = () => {
  const requests: Request[] = [];
  const answer = (request: Request): unknown => {
    switch (request.call) {
      case "spaces.create":
        return SPACE;
      case "write":
        return { change: "aa".repeat(32), ids: [EDGE] };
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

const ops = (requests: Request[]) =>
  (requests.find((r) => r.call === "write")?.args.ops ?? []) as Record<
    string,
    unknown
  >[];

describe("creating an edge", () => {
  test("space.create sends it without an id and gives the id the core derived", async () => {
    const { fake, requests } = core();
    const space = await (await connect(fake, { model, lock })).spaces.create();
    const written = await space.create(model.projectAreas, {
      project: PROJECT,
      area: AREA,
      note: "n",
    });
    expect(written.ids).toEqual([EDGE]);
    expect(ops(requests)).toEqual([
      {
        op: "create",
        collection: "projectAreas",
        values: {
          project: { space: SPACE, id: PROJECT },
          area: { space: SPACE, id: AREA },
          note: "n",
        },
      },
    ]);
  });

  test("tx.create of an edge is refused with notSupported, and nothing is written", async () => {
    const { fake, requests } = core();
    const space = await (await connect(fake, { model, lock })).spaces.create();
    await expect(
      space.write((tx) => {
        tx.create(model.projectAreas, { project: PROJECT, area: AREA });
      }),
    ).rejects.toMatchObject({ code: "notSupported" });
    expect(requests.some((r) => r.call === "write")).toBe(false);
  });

  test("any other collection keeps its id drawn on the device", async () => {
    const { fake, requests } = core();
    const space = await (await connect(fake, { model, lock })).spaces.create();
    await space.write((tx) => {
      tx.create(model.projects, { name: "p" });
    });
    expect(ops(requests)[0]?.id).toMatch(/^[0-9a-f]{32}$/);
  });
});
