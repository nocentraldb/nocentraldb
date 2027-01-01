// Measures how fast a second device catches up (NOC-755): two devices of
// one account, each the TypeScript SDK in a normal window on a fresh
// profile (engine.mjs), share a space through the local relay. The second
// device pauses syncing; the first writes `count` small objects, one write
// each, and waits until the relay holds them all. The second device then
// syncs again, and the measurement times, from that moment, when the
// first object becomes readable there and when the last one does. A
// device folds a space's changes in the relay's order, so the last object
// readable means every object is.
//
// It also times the first device's own writes of those objects, from the
// first write to the last, without the wait for the relay (NOC-1109): a
// piece of work on the same machine in the same run, which catch-up time
// can be set in relation to.
//
// measure-catchup.mjs prints it; long/catchUp.e2e.test.mjs judges it
// against the writes (catchUpLimit.mjs). The pairing follows
// richTextTwoDevices.e2e.test.mjs.
import { readFileSync } from "node:fs";
import { LOCK } from "./build.mjs";
import { startRelay } from "./relay.mjs";

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  tasks: nc.collection({ title: nc.string(), priority: nc.int() }),
})`;

/** A window of `browser` on the SDK's page, with the model and a wait. */
const device = async (browser, server) => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.goto(`${server.url}/`);
  await tab.waitForFunction(() => window.ready === true);
  await tab.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
    /** Resolves to the first truthy result of `check`, polled every `every` ms. */
    window.until = async (what, check, every = 50) => {
      const start = Date.now();
      for (;;) {
        const value = await check();
        if (value) return value;
        if (Date.now() - start > 30 * 60_000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, every));
      }
    };
  }, MODEL);
  return { tab, errors };
};

/**
 * Runs one catch-up of `count` changes in `browser`, with the pages that
 * `server` serves. Resolves to the milliseconds from the second device's
 * resume until its first object and its last object are readable, the
 * milliseconds the first device took to write them, the
 * changes per second over the whole catch-up, and the page errors of both
 * windows.
 */
export const catchUp = async ({ browser, server, count }) => {
  const { tab: laptop, errors } = await device(browser, server);
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const { tab: phone, errors: phoneErrors } = await device(browser, server);
    const asked = await phone.evaluate(
      async ({ lock, url }) => {
        const { nc, model } = window;
        window.db = await nc.open({
          model,
          lock,
          name: "phone",
          pairing: "request",
          relay: url,
        });
        return String(await window.db.invitation());
      },
      { lock, url: relay.url },
    );
    const paired = await laptop.evaluate(
      async ({ lock, url, asked }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "laptop", relay: url });
        window.space = await window.db.spaces.create();
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return { answer: String(answer), space: window.space.id };
      },
      { lock, url: relay.url, asked },
    );
    await phone.evaluate(async ({ answer, space }) => {
      const { nc } = window;
      await window.db.account.completePairing(nc.pairingAnswer(answer));
      window.space = await window.until("the phone holds the space", () =>
        window.db.spaces.get(space).catch(() => null),
      );
      await window.until(
        "the phone is caught up",
        () => window.db.sync.current().connection === "connected",
      );
      await window.db.sync.pause();
    }, paired);

    const ids = await laptop.evaluate(async (count) => {
      const { model, space, db } = window;
      const ids = [];
      const start = performance.now();
      for (let i = 0; i < count; i++) {
        const created = await space.create(model.tasks, {
          title: `Task ${i}`,
          priority: i % 5,
        });
        ids.push(created.ids[0]);
      }
      const writeMs = performance.now() - start;
      await window.until(
        "the relay holds every change",
        () => db.sync.current().unconfirmed === 0,
        200,
      );
      return { first: ids[0], last: ids[ids.length - 1], writeMs };
    }, count);

    const timing = await phone.evaluate(async ({ first, last }) => {
      const { model, space, db } = window;
      const readable = (id) => () =>
        space.get(model.tasks, id).then(
          (task) => task !== null && task !== undefined,
          () => false,
        );
      const start = performance.now();
      await db.sync.resume();
      await window.until("the first change is readable", readable(first), 20);
      const firstMs = performance.now() - start;
      await window.until("the last change is readable", readable(last), 20);
      return { firstMs, lastMs: performance.now() - start };
    }, ids);
    return {
      ...timing,
      writeMs: ids.writeMs,
      perSecond: count / (timing.lastMs / 1000),
      errors: [...errors, ...phoneErrors],
    };
  } finally {
    relay.stop();
  }
};
