// An agent's anchored edits (RFC 0013, "An agent: anchored edits";
// NOC-464): `space.readRichText(collection, id, field)` reads a rich-text
// field's Markdown with a version through the bridge's `richText.read`,
// and `nc.richText.edit(version, edits)` is a value that a create or an
// update writes into that field; the SDK sends it as `{ $edit: { version,
// edits } }`, and the core looks each quote up in the version read. The
// anchored-edit errors come back by their codes. Against a fake core;
// scripts/sdk-browser/richText.e2e.test.mjs runs an edit through the real
// core in Chromium, and the Rust SDK's tests hold what the core does.
import { describe, expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import {
  nc,
  type RichTextEdit,
  type RichTextReading,
  type RichTextVersion,
} from "../src/index.ts";

const model = nc.model({
  notes: nc.collection({ title: nc.string(), body: nc.richText() }),
});
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };
const SPACE = "0123456789abcdef0123456789abcdef";
const NOTE = "fedcba9876543210fedcba9876543210";
const VERSION = "aabbccddeeff00112233445566778899";

type Request = { id: number; call: string; args: Record<string, unknown> };

const fake = (options: { richText?: boolean; refuse?: string } = {}) => {
  const requests: Request[] = [];
  const core: Core = {
    call: async (bytes) => {
      const request = decode(bytes) as Request;
      requests.push(request);
      if (request.call === "write" && options.refuse !== undefined) {
        return encode({
          id: request.id,
          error: { code: options.refuse, message: "edit 0: refused" },
        });
      }
      const ok = (() => {
        switch (request.call) {
          case "open":
            return { richText: options.richText ?? true };
          case "spaces.create":
          case "spaces.get":
            return SPACE;
          case "write":
            return { change: "aa".repeat(32), ids: [] };
          case "richText.read":
            return { markdown: "We ship on **Friday**.", version: VERSION };
          default:
            return null;
        }
      })();
      return encode({ id: request.id, ok });
    },
    terminate: () => {},
    listen: () => {},
  };
  const calls = (call: string) => requests.filter((r) => r.call === call);
  const writes = () =>
    calls("write").map(
      (r) => (r.args.ops as { values: Record<string, unknown> }[])[0],
    );
  return { core, calls, writes };
};

describe("space.readRichText", () => {
  test("it reads the field through richText.read, with its Markdown and a version", async () => {
    const { core, calls } = fake();
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    const body = await space.readRichText(model.notes, NOTE, "body");
    expect(calls("richText.read")[0]?.args).toEqual({
      space: SPACE,
      collection: "notes",
      id: NOTE,
      field: "body",
    });
    expect(body.markdown).toBe("We ship on **Friday**.");
    expect(body.version).toBe(VERSION);
    expectTypeOf(body).toEqualTypeOf<RichTextReading>();
    expectTypeOf(body.version).toEqualTypeOf<RichTextVersion>();
  });

  test("a core without rich text answers notSupported", async () => {
    const { core, calls } = fake({ richText: false });
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    await expect(
      space.readRichText(model.notes, NOTE, "body"),
    ).rejects.toMatchObject({ code: "notSupported" });
    expect(calls("richText.read")).toEqual([]);
  });
});

describe("nc.richText.edit", () => {
  test("an update sends the version and the edits, in order, as $edit", async () => {
    const { core, writes } = fake();
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    const body = await space.readRichText(model.notes, NOTE, "body");
    await space.update(model.notes, NOTE, {
      body: nc.richText.edit(body.version, [
        {
          quote: "We ship on **Friday**.",
          replacement: "We ship on **Monday**, after the review.",
        },
        { after: "Outro.", insert: "A closing line." },
        { append: "Last." },
      ]),
    });
    expect(writes()[0]?.values).toEqual({
      body: {
        $edit: {
          version: VERSION,
          edits: [
            {
              quote: "We ship on **Friday**.",
              replacement: "We ship on **Monday**, after the review.",
            },
            { after: "Outro.", insert: "A closing line." },
            { append: "Last." },
          ],
        },
      },
    });
  });

  test("the quotes and replacements go as written, without the NFC of a string", async () => {
    const { core, writes } = fake();
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    const body = await space.readRichText(model.notes, NOTE, "body");
    const decomposed = "Café";
    await space.update(model.notes, NOTE, {
      body: nc.richText.edit(body.version, [
        { quote: decomposed, replacement: decomposed },
      ]),
    });
    expect(writes()[0]?.values).toEqual({
      body: {
        $edit: {
          version: VERSION,
          edits: [{ quote: decomposed, replacement: decomposed }],
        },
      },
    });
  });

  test.each([
    "anchorNotFound",
    "anchorAmbiguous",
    "anchorInsideMarkup",
    "versionExpired",
    "editNotSupported",
  ])("the core's refusal comes back as %s", async (code) => {
    const { core } = fake({ refuse: code });
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    const body = await space.readRichText(model.notes, NOTE, "body");
    await expect(
      space.update(model.notes, NOTE, {
        body: nc.richText.edit(body.version, [{ append: "Last." }]),
      }),
    ).rejects.toMatchObject({ name: "nc.Error", code });
  });

  test("only a rich-text field takes an edit, and an edit takes only a version a read gave", async () => {
    const { core } = fake();
    const db = await connect(core, { model, lock });
    const space = await db.spaces.get(SPACE);
    const body = await space.readRichText(model.notes, NOTE, "body");
    const edit = nc.richText.edit(body.version, [{ append: "Last." }]);
    expectTypeOf(edit).toEqualTypeOf<RichTextEdit>();
    const write = () =>
      space.update(model.notes, NOTE, {
        // @ts-expect-error: only a rich-text field takes an anchored edit
        title: edit,
      });
    // @ts-expect-error: a version is what readRichText gives, not any string
    const made = () => nc.richText.edit(VERSION, [{ append: "Last." }]);
    expect(write).toBeTypeOf("function");
    expect(made).toBeTypeOf("function");
  });
});
