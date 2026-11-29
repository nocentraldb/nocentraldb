// What moved out of a space (NOC-476; RFC 0016, "Later edits", "Two moves
// at once"; the shapes the owner decided on NOC-645, Carsten, 2026-11-29):
// `space.moves.laterEdits()` lists each moved object with the space it moved
// to and its later edits, each flat on its `kind` and named by `id`,
// `change` and `position`; `space.moves.carryOver(edits)` sends only those
// names and answers what `write` answers; `space.moves.conflicts()` lists
// the objects two moves sent to two spaces at once. They are the core's
// `space.moves.*` (crates/nocentraldb/src/bridge/moves.rs). Against a fake
// core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { type LaterEdit, nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string(), dueAt: nc.timestamp() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const OLD = "0123456789abcdef0123456789abcdef";
const NEW = "fedcba9876543210fedcba9876543210";
const LOST = "abababababababababababababababab";
const TASK = "11".repeat(16);
const CHANGE = "33".repeat(32);
const WRITTEN = "44".repeat(32);

/** Each edit as the core answers it, with its collection. */
const name = (position: number) => ({
  id: TASK,
  collection: "tasks",
  change: CHANGE,
  position,
});
const LATER = [
  {
    id: TASK,
    space: NEW,
    edits: [
      { ...name(0), kind: "set", field: "title", value: "offline" },
      { ...name(1), kind: "set", field: "dueAt", value: 1_700_000_000_000 },
      { ...name(2), kind: "set", field: "title", value: null },
      { ...name(3), kind: "add", field: "tags", elements: ["x"] },
      { ...name(4), kind: "remove", field: "tags", elements: ["y"] },
      { ...name(5), kind: "delete" },
      { ...name(6), kind: "restore" },
      { ...name(7), kind: "other" },
    ],
  },
];

/** A core that records each call and answers the `space.moves` calls. */
const fake = () => {
  const calls: { call: string; args: Record<string, unknown> }[] = [];
  const core: Core = {
    call: async (bytes) => {
      const { id, call, args } = decode(bytes) as {
        id: number;
        call: string;
        args: Record<string, unknown>;
      };
      calls.push({ call, args });
      switch (call) {
        case "spaces.get":
          return encode({ id, ok: args.space });
        case "space.status":
          return encode({ id, ok: { role: "admin" } });
        case "space.moves.laterEdits":
          return encode({ id, ok: LATER });
        case "space.moves.carryOver":
          return encode({ id, ok: { change: WRITTEN, ids: [] } });
        case "space.moves.conflicts":
          return encode({
            id,
            ok: [{ id: TASK, space: NEW, lost: [LOST] }],
          });
        default:
          return encode({ id, ok: null });
      }
    },
    terminate: () => {},
    listen: () => {},
  };
  return { core, calls };
};

const asked = (calls: ReturnType<typeof fake>["calls"], call: string) =>
  calls.filter((c) => c.call === call).map((c) => c.args);

test("laterEdits gives each moved object, the space it moved to and its edits, flat on their kind", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);

  const later = await old.moves.laterEdits();

  expect(asked(calls, "space.moves.laterEdits")).toEqual([{ space: OLD }]);
  const at = (position: number) => ({ id: TASK, change: CHANGE, position });
  expect(later).toEqual([
    {
      id: TASK,
      space: NEW,
      edits: [
        { ...at(0), kind: "set", field: "title", value: "offline" },
        {
          ...at(1),
          kind: "set",
          field: "dueAt",
          value: new Date(1_700_000_000_000),
        },
        { ...at(2), kind: "set", field: "title", value: null },
        { ...at(3), kind: "add", field: "tags", elements: ["x"] },
        { ...at(4), kind: "remove", field: "tags", elements: ["y"] },
        { ...at(5), kind: "delete" },
        { ...at(6), kind: "restore" },
        { ...at(7), kind: "other" },
      ],
    },
  ]);
  expectTypeOf(later).toEqualTypeOf<
    {
      readonly id: string;
      readonly space: string;
      readonly edits: readonly LaterEdit[];
    }[]
  >();
});

test("a later edit is a union on its kind, named by id, change and position", () => {
  expectTypeOf<LaterEdit["kind"]>().toEqualTypeOf<
    "set" | "add" | "remove" | "delete" | "restore" | "other"
  >();
  expectTypeOf<Extract<LaterEdit, { kind: "set" }>>().toEqualTypeOf<{
    readonly id: string;
    readonly change: string;
    readonly position: number;
    readonly kind: "set";
    readonly field: string;
    readonly value: unknown;
  }>();
  expectTypeOf<Extract<LaterEdit, { kind: "add" | "remove" }>>().toEqualTypeOf<{
    readonly id: string;
    readonly change: string;
    readonly position: number;
    readonly kind: "add" | "remove";
    readonly field: string;
    readonly elements: readonly unknown[];
  }>();
  expectTypeOf<
    Extract<LaterEdit, { kind: "delete" | "restore" | "other" }>
  >().toEqualTypeOf<{
    readonly id: string;
    readonly change: string;
    readonly position: number;
    readonly kind: "delete" | "restore" | "other";
  }>();
});

test("carryOver sends each edit only by its id, change and position, and answers what write answers", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);
  const [object] = await old.moves.laterEdits();
  if (object === undefined) throw new Error("later edits");

  const written = await old.moves.carryOver(object.edits.slice(0, 2));

  expect(asked(calls, "space.moves.carryOver")).toEqual([
    {
      space: OLD,
      edits: [
        { id: TASK, change: CHANGE, position: 0 },
        { id: TASK, change: CHANGE, position: 1 },
      ],
    },
  ]);
  expect(written).toEqual({ change: WRITTEN, ids: [] });
  expectTypeOf(written).toEqualTypeOf<{
    readonly change: string;
    readonly ids: readonly string[];
  }>();
});

test("conflicts gives each object two moves sent to two spaces, the space that won and those that lost", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);

  const twice = await old.moves.conflicts();

  expect(asked(calls, "space.moves.conflicts")).toEqual([{ space: OLD }]);
  expect(twice).toEqual([{ id: TASK, space: NEW, lost: [LOST] }]);
  expectTypeOf(twice).toEqualTypeOf<
    {
      readonly id: string;
      readonly space: string;
      readonly lost: readonly string[];
    }[]
  >();
});
