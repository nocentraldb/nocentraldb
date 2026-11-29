// End to end (NOC-668): references in an ad-hoc copy, through the
// TypeScript SDK in a browser on the real core (Carsten, 2026-11-29,
// NOC-676 C, which replaces NOC-619 A; RFC 0009, "Sub-agents and ad-hoc
// spaces"). A reference among objects copied in one call names the copy in
// the ad-hoc space; a reference to an object that was not copied is
// cleared and counted in clearedLinks. Run as sdk.e2e.test.mjs is: by the task
// `repo:sdk-browser`, not by `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

let server;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  server = await startServer({ port: 0 });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await server?.close();
});

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  projects: nc.collection({ name: nc.string() }),
  tasks: nc.collection({ title: nc.string(), customer: nc.ref("projects") }),
})`;

test("db.spaces.createAdHoc points a reference among the copies at the copy, and clears one to an object not copied", async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);

  const result = await opened.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "adhoc-references" });
      const space = await db.spaces.create();
      const {
        ids: [p],
      } = await space.write((tx) => {
        tx.create(model.projects, { name: "Launch" });
      });
      const {
        ids: [t],
      } = await space.write((tx) => {
        tx.create(model.tasks, {
          title: "A",
          customer: { space: space.id, id: p },
        });
      });
      const task = await space.get(model.tasks, t);
      const project = await space.get(model.projects, p);

      const together = await db.spaces.createAdHoc({ copy: [task, project] });
      const [{ copy: copyT }, { copy: copyP }] = together.copies;
      const copied = await together.space.get(model.tasks, copyT);

      const alone = await db.spaces.createAdHoc({ copy: [task] });
      const notCopied = await alone.space.get(
        model.tasks,
        alone.copies[0].copy,
      );
      await db.close();
      return {
        together: {
          space: together.space.id,
          copyP,
          customer: copied?.customer,
          clearedLinks: together.clearedLinks,
        },
        alone: {
          customer: notCopied?.customer,
          clearedLinks: alone.clearedLinks,
        },
      };
    },
    { lock, MODEL },
  );

  assert.deepEqual(result.together.customer, {
    space: result.together.space,
    id: result.together.copyP,
  });
  assert.equal(result.together.clearedLinks, 0);
  assert.equal(result.alone.customer, null);
  assert.equal(result.alone.clearedLinks, 1);
  assert.deepEqual(errors, []);
});
