// The relay side of the browser tests of stored files on OPFS
// (storedFilesTabsRelay.e2e.test.mjs, storedFilesUpdate.e2e.test.mjs,
// storedFilesMove.e2e.test.mjs): two tabs that add files and a reader on
// another device, syncing through the local relay behind a proxy, spaces
// they share, and files added on one device and kept on the other.
import { startRelay } from "./relay.mjs";
import {
  BYTES_OF,
  env,
  eventually,
  opened,
  tab,
} from "./storedFilesTabsKit.mjs";

/** A new space `page` creates, with the database of `readerPage` added as a writer; answers its id. */
export const sharedSpace = async (page, readerPage) => {
  const asked = await readerPage.evaluate(async () =>
    String(await window.db.invitation()),
  );
  return page.evaluate(async (asked) => {
    const space = await window.db.spaces.create();
    const invited = window.nc.invitation(asked);
    // The first space confirms the member's fingerprint; a member this
    // database knows already is added without it.
    const fingerprint = await space.members
      .add(invited, { role: "writer" })
      .then(
        () => null,
        (error) => error.fingerprint,
      );
    if (fingerprint)
      await space.members.add(invited, { role: "writer", fingerprint });
    return space.id;
  }, asked);
};

/**
 * Two tabs of one origin that add files, and a reader in another browser
 * context, all syncing through the local relay behind `proxy`; the reader
 * is a writer of a space the adders created. The adders open with
 * `options` as well. Answers { adders, reader, space, relay, close }.
 */
export const relayed = async (proxy, readers = 1, options = {}) => {
  const adding = await env.browser.newContext();
  const first = await tab(adding, "files", true, options);
  const invitation = await first.page.evaluate(async () =>
    String(await window.db.invitation()),
  );
  const relay = await startRelay([
    "--public-url",
    proxy.url,
    "--allow-invitation",
    invitation,
  ]);
  proxy.to(Number(new URL(relay.url).port));
  await first.page.evaluate((url) => window.giveRelay(url), proxy.ws);
  const second = await tab(adding, "files", proxy.ws, options);
  const reading = await env.browser.newContext();
  const reader = [];
  for (let i = 0; i < readers; i += 1) {
    reader.push(await tab(reading, "reader", proxy.ws));
  }
  const space = await sharedSpace(first.page, reader[0].page);
  return {
    adders: [first, second],
    reader,
    space,
    relay,
    close: async () => {
      await adding.close();
      await reading.close();
      relay.stop();
    },
  };
};

/** Adds a Blob of `size` bytes in `space` from `page` and sets it on a task; answers the task's id. */
export const addAndWriteIn = (page, space, size) =>
  page.evaluate(
    async ({ space, size, BYTES_OF }) => {
      const bytesOf = new Function(`return ${BYTES_OF}`)();
      const project = await window.db.spaces.get(space);
      const file = await project.files.add(new Blob([bytesOf(size)]), {
        type: "image/jpeg",
      });
      const { ids } = await project.create(window.model.tasks, {
        title: "uploaded",
        status: "open",
        priority: 1,
        original: file,
      });
      return ids[0];
    },
    { space, size, BYTES_OF },
  );

/** Waits until the reader holds the task, keeps its file, and answers what `opened` answers. */
export const keptByReader = async (page, space, task) => {
  await eventually(
    () =>
      page.evaluate(
        async ({ space, task }) => {
          try {
            const project = await window.db.spaces.get(space);
            const read = await project.get(window.model.tasks, task);
            return read?.original ? true : "no task yet";
          } catch (error) {
            return error.code ?? String(error);
          }
        },
        { space, task },
      ),
    "the reader holds the task",
  );
  await page.evaluate(
    async ({ space, task }) => {
      const project = await window.db.spaces.get(space);
      const read = await project.get(window.model.tasks, task);
      await project.files.keep(read.original);
    },
    { space, task },
  );
  return opened(page, space, task);
};
