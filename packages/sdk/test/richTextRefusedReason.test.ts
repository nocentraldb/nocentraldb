// A write the core refuses turns the binding read-only with the
// refusal's code as the reason, for every code the core refuses with
// (NOC-766): the binding writes on its own, at a pause, a hide or a
// close, so the status is where an app reads why. A write that fails
// without a code keeps the reason the binding opened with.
import { expect, test } from "vitest";
import * as Y from "yjs";
import { NcError } from "../src/error.ts";
import { bind, type RichTextPort } from "../src/richText/binding.ts";

const port = (write: RichTextPort["write"]): RichTextPort => ({
  pull: async () => Y.encodeStateAsUpdate(new Y.Doc()),
  write,
  close: async () => {},
});

const settle = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};

const refusedWith = async (
  error: unknown,
  opened: { writable: boolean } = { writable: true },
) => {
  const state = Y.encodeStateAsUpdate(new Y.Doc());
  const body = bind(
    { client: 7, state, ...opened },
    port(async () => {
      throw error;
    }),
  );
  const heard: unknown[] = [];
  body.onStatus((status) => heard.push(status));
  const root = body.doc.getXmlFragment("default");
  body.doc.transact(() => root.insert(0, [new Y.XmlText("Hi")]));
  await body.hidden();
  await settle();
  return { body, heard };
};

for (const code of ["notAllowed", "tooLarge", "notMember", "invalidValue"]) {
  test(`a write refused with ${code} turns the binding read-only with that code as the reason`, async () => {
    const { body, heard } = await refusedWith(new NcError(code, "refused"));
    expect(body.status).toEqual({ status: "readOnly", reason: code });
    expect(heard).toEqual([{ status: "readOnly", reason: code }]);
  });
}

test("a write that fails without a code keeps the reason the binding opened with", async () => {
  const { body } = await refusedWith(new Error("the worker is gone"));
  expect(body.status).toEqual({ status: "readOnly" });
});
