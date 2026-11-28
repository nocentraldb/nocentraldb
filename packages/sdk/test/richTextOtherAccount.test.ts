// A member of another account than the space's creating account (RFC
// 0013, "A member of another account"): until a dependency update, its
// binding opens read-only with the reason `richTextOtherAccount`, which
// the bridge answers on `richText.open`; a write the core refuses with
// that code turns the binding read-only with the same reason. A reader's
// binding stays plain `readOnly`.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { NcError } from "../src/error.ts";
import { bind, type RichTextPort } from "../src/richText/binding.ts";
import { openRichText } from "../src/richText/port.ts";

const target = {
  space: "0123456789abcdef0123456789abcdef",
  collection: "notes",
  id: "fedcba9876543210fedcba9876543210",
  field: "body",
};

const port = (write: RichTextPort["write"]): RichTextPort => ({
  pull: async () => Y.encodeStateAsUpdate(new Y.Doc()),
  write,
  close: async () => {},
});

const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

test("the port answers the bridge's read-only reason", async () => {
  const ask = async (call: string) =>
    call === "richText.open"
      ? {
          lease: 1,
          client: 7,
          clock: 0,
          writable: false,
          readOnly: "richTextOtherAccount",
          state: new Uint8Array([0, 0]),
        }
      : null;
  const { opened } = await openRichText(ask, target);
  expect(opened).toEqual({
    client: 7,
    state: new Uint8Array([0, 0]),
    writable: false,
    readOnly: "richTextOtherAccount",
  });
});

test("the binding of a member of another account is read-only with its reason from the start", () => {
  const state = Y.encodeStateAsUpdate(new Y.Doc());
  const body = bind(
    { client: 7, state, writable: false, readOnly: "richTextOtherAccount" },
    port(async () => {}),
  );
  expect(body.writable).toBe(false);
  expect(body.status).toEqual({
    status: "readOnly",
    reason: "richTextOtherAccount",
  });
});

test("a write refused with richTextOtherAccount turns the binding read-only with that reason", async () => {
  const state = Y.encodeStateAsUpdate(new Y.Doc());
  const body = bind(
    { client: 7, state, writable: true },
    port(async () => {
      throw new NcError("richTextOtherAccount", "refused");
    }),
  );
  const root = body.doc.getXmlFragment("default");
  body.doc.transact(() => root.insert(0, [new Y.XmlText("Hi")]));
  await body.hidden();
  await settle();
  expect(body.status).toEqual({
    status: "readOnly",
    reason: "richTextOtherAccount",
  });
});
