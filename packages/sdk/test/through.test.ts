// An index through a reference in the TypeScript SDK (RFC 0018, "An index
// through a reference, with fields of the referenced object"): an index
// names a field of the object a reference names as `reference.field`,
// `ncdb model build` writes it as its path, a query fixes it with a value
// of the target's field type, and each item of a page carries, under
// `$targets`, the target of each reference the index reads through, as
// `space.get` reads it in its own space. Against a fake core that answers
// the worker bridge's protocol.
import { describe, expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";

const DESCRIBE = Symbol.for("nocentraldb.model.describe");

const model = nc.model({
  projects: nc.collection({
    state: nc.oneOf(["active", "done"]),
    priority: nc.int(),
  }),
  areas: nc.collection({ name: nc.string() }),
  projectAreas: nc.edge(
    { project: "projects", area: "areas" },
    {},
    {
      indexes: {
        active: nc.index({
          where: ["area", "project.state"],
          orderBy: ["-project.priority"],
        }),
      },
    },
  ),
});

type Described = {
  collections: Record<string, { indexes: Record<string, unknown> }>;
};
const draft = (): Described => {
  const describe = (model as unknown as Record<symbol, () => Described>)[
    DESCRIBE
  ];
  if (describe === undefined) throw new Error("not a model");
  return describe();
};

describe("the build", () => {
  test("reads a through field as its path", () => {
    expect(draft().collections.projectAreas?.indexes.active).toEqual({
      equal: 2,
      fields: [
        { direction: "asc", field: "area" },
        { direction: "asc", field: "project.state" },
        { direction: "desc", field: "project.priority" },
      ],
    });
  });
});

describe("types", () => {
  test("a query fixes a through field with a value of the target's field type", () => {
    expectTypeOf(model.projectAreas.indexes.active.where)
      .parameter(0)
      .toEqualTypeOf<{ space: string; id: string } | null>();
    expectTypeOf(model.projectAreas.indexes.active.where)
      .parameter(1)
      .toEqualTypeOf<"active" | "done" | nc.Unknown | null>();
  });
});

const SPACE = "0123456789abcdef0123456789abcdef";
const TEAM = "abcdefabcdefabcdefabcdefabcdefab";
const EDGE = "fedcba9876543210fedcba9876543210";
const PROJECT = "11111111111111111111111111111111";
const AREA = "22222222222222222222222222222222";

type Request = { id: number; call: string; args: Record<string, unknown> };

describe("a page", () => {
  test("gives each item's targets as space.get reads them", async () => {
    const requests: Request[] = [];
    const answer = (request: Request): unknown => {
      switch (request.call) {
        case "open":
          return { model: { id: "00112233445566778899aabbccddeeff" } };
        case "find":
          return {
            items: [
              {
                $id: EDGE,
                $space: SPACE,
                $deleted: false,
                fields: {
                  project: { space: TEAM, id: PROJECT },
                  area: { space: SPACE, id: AREA },
                },
                $targets: {
                  project: {
                    collection: "projects",
                    object: {
                      $id: PROJECT,
                      $space: TEAM,
                      $deleted: false,
                      fields: { state: "active", priority: 3 },
                    },
                  },
                },
              },
            ],
            cursor: null,
            hasMore: false,
          };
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
    const db = await connect(fake, {
      model,
      lock: { model: { id: "00112233445566778899aabbccddeeff" } },
    });
    const page = await db.find(
      model.projectAreas.indexes.active
        .where({ space: SPACE, id: AREA }, "active")
        .take(10),
    );
    const find = requests.find((r) => r.call === "find");
    expect(
      (find?.args.query as { equal?: unknown[] } | undefined)?.equal,
    ).toEqual([{ space: SPACE, id: AREA }, "active"]);
    const item = page.items[0];
    expectTypeOf(item?.$targets.project.priority).toEqualTypeOf<
      number | undefined
    >();
    expectTypeOf(item?.$targets.project.$id).toEqualTypeOf<
      string | undefined
    >();
    expect(item?.$id).toBe(EDGE);
    expect(item?.$targets.project).toEqual({
      $id: PROJECT,
      $space: TEAM,
      $deleted: false,
      state: "active",
      priority: 3,
    });
  });
});
