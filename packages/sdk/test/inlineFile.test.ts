// An inline file in the TypeScript SDK (RFC 0005, "Field types"; RFC 0009,
// "Field operations per field type", "Get by id"; Carsten, 2026-12-05,
// NOC-804): `nc.file({ inline: true })` locks as `ncdb/file` with
// `inline: true`, may be personal, is no set element, and `nc.file()`
// without the option, a stored file, is not built yet. Against a fake core
// that answers the worker bridge's protocol: a write sends
// `{ bytes, name, type }`, the bytes a Uint8Array, and leaves out what a
// read adds, `size`; `null` clears it; `space.get` gives
// `{ name, type, size, bytes }`.
import { describe, expect, expectTypeOf, test } from "vitest";
import { decode, encode } from "../src/cbor.ts";
import { type Core, connect } from "../src/connect.ts";
import { nc } from "../src/index.ts";
import { lockOutOfDate } from "../src/lockCheck.ts";

const DESCRIBE = Symbol.for("nocentraldb.model.describe");
const draft = (model: object): unknown =>
  (model as Record<symbol, () => unknown>)[DESCRIBE]?.();

const model = nc.model({
  images: nc.collection({
    title: nc.string(),
    preview: nc.file({ inline: true }),
  }),
  people: nc.collection({
    photo: nc.file({ inline: true }).personal({ person: "self" }),
  }),
});

const SPACE = "0123456789abcdef0123456789abcdef";
const OBJECT = "fedcba9876543210fedcba9876543210";
const lock = { model: { id: "00112233445566778899aabbccddeeff" } };

type Request = { id: number; call: string; args: Record<string, unknown> };

/** A core with a space, which answers a get with `fields`. */
const core = (fields: Record<string, unknown> = {}) => {
  const requests: Request[] = [];
  const answer = (request: Request): unknown => {
    switch (request.call) {
      case "spaces.create":
        return SPACE;
      case "write":
        return { change: "aa".repeat(32), ids: [OBJECT] };
      case "get":
        return { $id: OBJECT, $space: SPACE, $deleted: false, fields };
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

const written = (requests: Request[]) => {
  const write = requests.find((r) => r.call === "write");
  const ops = (write?.args.ops ?? []) as { values: Record<string, unknown> }[];
  return ops[0]?.values;
};

describe("nc.file in the schema", () => {
  test("an inline file locks as ncdb/file with inline, and may be personal", () => {
    const described = draft(model) as {
      collections: Record<string, { fields: Record<string, unknown> }>;
    };
    expect(described.collections.images?.fields.preview).toEqual({
      type: "ncdb/file",
      inline: true,
      rule: 1,
    });
    expect(described.collections.people?.fields.photo).toEqual({
      type: "ncdb/file",
      inline: true,
      rule: 1,
      personal: { person: "self" },
    });
  });

  test("a stored file is not built yet, and a file is no set element", () => {
    const stored = nc.model({
      images: nc.collection({ original: nc.file() }),
    });
    expect(() => draft(stored)).toThrow(/images\.original: nc\.file\(\)/);
    const inSet = nc.model({
      images: nc.collection({
        previews: nc.set(nc.file({ inline: true })),
      }),
    });
    expect(() => draft(inSet)).toThrow(/images\.previews: a set's element/);
  });

  test("a lock whose file field is not inline is out of date", () => {
    const old = {
      collections: {
        images: {
          fields: {
            preview: { type: "ncdb/file", rule: 1, since: 1 },
            title: { type: "ncdb/string", rule: 1, since: 1 },
          },
          since: 1,
        },
      },
    };
    const images = nc.model({
      images: nc.collection({
        title: nc.string(),
        preview: nc.file({ inline: true }),
      }),
    });
    expect(lockOutOfDate(images, old)).toContain("images.preview");
    const current = structuredClone(old);
    (
      current.collections.images.fields.preview as Record<string, unknown>
    ).inline = true;
    expect(lockOutOfDate(images, current)).toBeUndefined();
  });

  test("it reads as { bytes, name, type, size } and takes { bytes, name, type }", () => {
    type Image = nc.Infer<typeof model.images>;
    expectTypeOf<Image["preview"]>().toEqualTypeOf<
      | { bytes: Uint8Array; name?: string; type: string; size: number }
      | undefined
    >();
  });
});

describe("writing an inline file", () => {
  test("it travels as { bytes, name, type }, without a size a read gave", async () => {
    const { fake, requests } = core();
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();
    const bytes = new Uint8Array([1, 2, 3]);
    await space.create(model.images, {
      preview: { bytes, name: "a.webp", type: "image/webp", size: 3 } as never,
    });
    expect(written(requests)).toEqual({
      preview: { bytes, name: "a.webp", type: "image/webp" },
    });
  });

  test("name and type may be left out, and null clears it", async () => {
    const { fake, requests } = core();
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();
    const bytes = new Uint8Array([9]);
    await space.create(model.images, { preview: { bytes } });
    await space.update(model.images, OBJECT, { preview: null });
    const writes = requests.filter((r) => r.call === "write");
    const values = writes.map(
      (w) => (w.args.ops as { values: Record<string, unknown> }[])[0]?.values,
    );
    expect(values).toEqual([{ preview: { bytes } }, { preview: null }]);
  });

  test("bytes that are no Uint8Array are refused before the core", async () => {
    const { fake, requests } = core();
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();
    for (const preview of [
      "a file",
      [1, 2, 3],
      { bytes: [1, 2, 3] },
      { bytes: "abc" },
      { bytes: new Uint8Array(1), name: 1 },
      { bytes: new Uint8Array(1), type: true },
    ]) {
      const refused = await space
        .create(model.images, { preview } as never)
        .catch((e) => e);
      expect(refused.code, JSON.stringify(preview)).toBe("invalidValue");
    }
    expect(requests.map((r) => r.call)).not.toContain("write");
  });
});

describe("reading an inline file", () => {
  test("space.get gives { name, type, size, bytes }, the bytes a Uint8Array", async () => {
    const bytes = new Uint8Array([4, 5, 6]);
    const { fake } = core({
      preview: { bytes, size: 3, type: "image/webp" },
    });
    const db = await connect(fake, { model, lock });
    const space = await db.spaces.create();
    const image = await space.get(model.images, OBJECT);
    expect(image?.preview).toEqual({ bytes, size: 3, type: "image/webp" });
    expect(image?.preview?.bytes).toBeInstanceOf(Uint8Array);
    expect(image?.preview?.name).toBeUndefined();
  });
});
