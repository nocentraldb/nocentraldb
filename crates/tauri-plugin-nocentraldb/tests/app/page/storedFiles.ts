// The test app's stored-file phase (NOC-853; RFC 0022, "On a member"): a
// stored file added through `core: tauri()` lands in the native store the
// plugin keeps beside the database, opens with the same bytes, is kept,
// and is still there once the database opens again. No relay: the file
// is local from its add.

import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";
import base from "../../../../nocentraldb/tests/model/model.lock.json";

/** The test model's lock with a stored file on tasks, as the browser's stored-file tests build it. */
const lock = (() => {
  const copy = structuredClone(base) as {
    collections: { tasks: { fields: Record<string, unknown> } };
  };
  copy.collections.tasks.fields.original = {
    rule: 1,
    since: 1,
    type: "ncdb/file",
  };
  return copy;
})();

const model = nc.model({
  tasks: nc.collection({
    title: nc.string(),
    original: nc.file(),
  }),
});

const NAME = "e2e-files";
/** More than one chunk of a sealed file (64 KiB). */
const SIZE = 300_000;

const open = () => nc.open({ model, lock, name: NAME, core: tauri() });

/** The bytes of the file, the same on every run. */
const bytes = () => {
  const out = new Uint8Array(SIZE);
  for (let i = 0; i < SIZE; i += 1) out[i] = (i * 7) % 251;
  return out;
};

/** Whether `got` holds exactly the bytes of the file. */
const same = (got: Uint8Array) => {
  const want = bytes();
  return got.length === want.length && got.every((b, i) => b === want[i]);
};

type Check = (step: string, ok: boolean, detail?: string) => Promise<void>;

/** The phase: adds, writes, opens and keeps a stored file, then opens the database again and reads it; answers when it is done. */
export const storedFiles = async (check: Check): Promise<boolean> => {
  const db = await open();
  const space = await db.spaces.create();
  const file = await space.files.add(new Blob([bytes()]), {
    name: "original.jpg",
    type: "image/jpeg",
  });
  await check(
    "a stored file is added through the plugin",
    file.size === SIZE && file.type === "image/jpeg",
    JSON.stringify(file),
  );

  const { ids } = await space.create(model.tasks, {
    title: "Photo",
    original: file,
  });
  const task = ids[0] as string;
  const read = (await space.get(model.tasks, task))?.original;
  await check("a write sets it", read?.id === file.id);
  if (!read) return true;

  const opened = await space.files.open(read);
  const got = opened.state === "here" ? await opened.bytes() : undefined;
  await check(
    "it opens here with the bytes it was added with",
    got !== undefined && same(got),
    `${opened.state}, ${got?.length ?? 0} bytes`,
  );

  await space.files.keep(read);
  const info = await space.files.info(read);
  await check("keep holds it local", info.local, JSON.stringify(info));
  await db.close();

  const again = await open();
  const reopened = await again.spaces.get(space.id);
  const later = (await reopened.get(model.tasks, task))?.original;
  const after = later ? await reopened.files.open(later) : undefined;
  const bytesAfter = after?.state === "here" ? await after.bytes() : undefined;
  await check(
    "it is still here once the database opens again",
    bytesAfter !== undefined && same(bytesAfter),
    `${after?.state}, ${bytesAfter?.length ?? 0} bytes`,
  );
  await again.close();
  return true;
};
