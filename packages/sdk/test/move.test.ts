// Moving objects to another space (NOC-476; RFC 0016, "The SDK call and its
// notice"; RFC 0009, "Moving an object"): `space.move(objects, destination)`
// takes the objects the SDK read, as `createAdHoc` does, and gives `{ notice,
// ids, clearedLinks, conflicts }`; a read of the trace names the space the
// object moved to. They are the core's `space.move` and `get`
// (crates/nocentraldb/src/bridge/moves.rs). Against a fake core.
import { expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { type Notice, nc } from "../src/index.ts";

const model = nc.model({
  tasks: nc.collection({ title: nc.string() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

const OLD = "0123456789abcdef0123456789abcdef";
const NEW = "fedcba9876543210fedcba9876543210";
const TASK = "11".repeat(16);
const TRACE = "22".repeat(16);

const MOVED = {
  code: "objectMoved",
  text: "The members of the old space keep the history of these objects.",
};

/** A core that records each call and answers a get, a move and a refused write. */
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
        case "get":
          return encode({
            id,
            ok:
              args.id === TRACE
                ? {
                    $id: TRACE,
                    $space: OLD,
                    $deleted: false,
                    $moved: { space: NEW },
                    fields: { title: null },
                  }
                : {
                    $id: args.id,
                    $space: args.space,
                    $deleted: false,
                    fields: { title: "A" },
                  },
          });
        case "spaces.get":
          return encode({ id, ok: args.space });
        case "space.status":
          return encode({ id, ok: { role: "admin" } });
        case "space.move":
          return encode({
            id,
            ok: {
              notice: MOVED,
              ids: [TASK],
              clearedLinks: 2,
              conflicts: [{ id: TASK, field: "title" }],
            },
          });
        case "write":
          return encode({
            id,
            error: { code: "moved", message: `moved to ${NEW}` },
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

test("space.move sends each object the SDK read, and the destination's id", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);
  const destination = await db.spaces.get(NEW);
  const task = await old.get(model.tasks, TASK);
  if (task === undefined) throw new Error("read");

  await old.move([task], destination);

  expect(asked(calls, "space.move")).toEqual([
    {
      space: OLD,
      objects: [{ space: OLD, collection: "tasks", id: TASK }],
      destination: NEW,
    },
  ]);
});

// `conflicts` waits for the owner's answer on its element's shape (NOC-476,
// Q1): until then the SDK gives no `conflicts`, which the core answers.
test("space.move gives the notice, the ids and the cleared links, and no conflicts yet", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);
  const task = await old.get(model.tasks, TASK);
  if (task === undefined) throw new Error("read");

  const moved = await old.move([task], await db.spaces.get(NEW));

  expect(moved.notice).toEqual(MOVED);
  expect(moved.ids).toEqual([TASK]);
  expect(moved.clearedLinks).toBe(2);
  expect(moved).not.toHaveProperty("conflicts");
  expectTypeOf(moved.notice).toEqualTypeOf<Notice>();
  expectTypeOf(moved.ids).toEqualTypeOf<readonly string[]>();
  expectTypeOf(moved.clearedLinks).toEqualTypeOf<number>();
});

test("an object the SDK did not read is refused with invalidValue, before the core", async () => {
  const { core, calls } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);
  const task = await old.get(model.tasks, TASK);
  if (task === undefined) throw new Error("read");

  // A spread is a new object: the SDK no longer knows its collection.
  await expect(
    old.move([{ ...task }], await db.spaces.get(NEW)),
  ).rejects.toMatchObject({ code: "invalidValue" });
  expect(asked(calls, "space.move")).toEqual([]);
});

// Whether a trace also carries `$space` and `$deleted`, and how its type
// reads, waits for the owner's answer (NOC-476, Q3): until then the read is
// RFC 0016's `{ $id, $moved: { space } }`, and no public type names it.
test("a read of a trace gives $id and $moved with the new space, and no fields", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);

  const trace = await old.get(model.tasks, TRACE);

  expect(trace).toEqual({ $id: TRACE, $moved: { space: NEW } });
});

test("a read of a live object carries no $moved", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const task = await (await db.spaces.get(OLD)).get(model.tasks, TASK);

  expect(task).not.toHaveProperty("$moved");
});

test("a write to a moved object is refused with moved", async () => {
  const { core } = fake();
  const db = await connect(core, { model, lock });
  const old = await db.spaces.get(OLD);

  await expect(
    old.update(model.tasks, TRACE, { title: "B" }),
  ).rejects.toMatchObject({ code: "moved", message: `moved to ${NEW}` });
});
