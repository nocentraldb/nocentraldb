// What a listener already has, as a takeover reads it again (NOC-1063):
// `same` must call two reads of the same object the same, for every kind
// of value an item can hold on main, or a listener that reads would take
// a hidden tab's database over again and again for that collection. The
// values are as the bridge answers them (crates/nocentraldb/src/bridge/
// values.rs, `value_of`) and as the SDK reads them: a timestamp as a
// Date, the rest as the CBOR decoder gives it.
import { expect, test } from "vitest";
import { Cursor } from "../src/query.ts";
import { listenersOf, same } from "../src/same.ts";

/** An item as two reads give it, each a fresh value. */
const item = () => ({
  $id: "00".repeat(16),
  $space: "11".repeat(16),
  $deleted: false,
  title: "a task", // text, an id, a day, an option, a rich-text field's Markdown
  priority: 3, // an integer
  estimate: Number.NaN, // a float, also NaN
  urgent: true, // a boolean
  owner: null, // an unset field, a stored file in TypeScript
  dueAt: new Date(1_767_000_000_000), // a timestamp
  doneOn: "2026-12-29", // a day
  tags: ["b", "a"], // a set or a list
  customer: { space: "22".repeat(16), id: "33".repeat(16) }, // a reference
  status: { unknown: "archived" }, // an option the lock does not list
  attachment: {
    bytes: new Uint8Array([1, 2, 3]),
    size: 3,
    type: "text/plain",
    name: "a.txt",
  }, // an inline file
  plugin: { 1: "one", nested: [{ deep: 1 }] }, // a plugin field's CBOR
  $targets: { customer: { $id: "33".repeat(16), name: "Ada" } }, // through a reference
});

test("two reads of the same item are the same, whatever kinds of values it holds", () => {
  expect(same(item(), item())).toBe(true);
  expect(same([item(), item()], [item(), item()])).toBe(true);
});

test("an item that differs in any one value is not the same", () => {
  const changes: Record<string, unknown>[] = [
    { title: "another" },
    { priority: 4 },
    { estimate: 1.5 },
    { urgent: false },
    { owner: "someone" },
    { dueAt: new Date(1_767_000_000_001) },
    { doneOn: "2026-12-30" },
    { tags: ["a", "b"] },
    { customer: { space: "22".repeat(16), id: "44".repeat(16) } },
    { status: { unknown: "other" } },
    {
      attachment: {
        bytes: new Uint8Array([1, 2, 4]),
        size: 3,
        type: "text/plain",
        name: "a.txt",
      },
    },
    { plugin: { 1: "one", nested: [{ deep: 2 }] } },
    { $deleted: true },
    { extra: 1 },
  ];
  for (const change of changes) {
    expect(same(item(), { ...item(), ...change }), JSON.stringify(change)).toBe(
      false,
    );
  }
  const { attachment: _, ...without } = item();
  expect(same(item(), without)).toBe(false);
});

test("a value of another kind is not the same, and an object of a class is the same only as itself", () => {
  expect(same(new Date(0), 0)).toBe(false);
  expect(same(new Uint8Array([1]), [1])).toBe(false);
  expect(same([], {})).toBe(false);
  expect(same(null, {})).toBe(false);
  const cursor = new Cursor({}, 1);
  expect(same(cursor, cursor)).toBe(true);
  expect(same(cursor, new Cursor({}, 1))).toBe(false);
});

test("listenersOf gives each listener a value only when it differs from its last one", () => {
  const listeners = listenersOf<unknown>();
  const first: unknown[] = [];
  const second: unknown[] = [];
  const one = (value: unknown) => first.push(value);
  listeners.add(one);
  listeners.deliver(item());
  listeners.deliver(item());
  listeners.add((value) => second.push(value));
  listeners.deliver(item());
  listeners.deliver({ ...item(), priority: 9 });
  listeners.deliver(item(), true);
  expect(first).toHaveLength(3);
  expect(second).toHaveLength(3);
});
