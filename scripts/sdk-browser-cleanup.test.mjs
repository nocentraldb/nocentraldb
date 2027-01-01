// The helpers the browser tests start their relay and server with
// (scripts/sdk-browser) let a test process end even when a test fails
// before it stops them (NOC-1056): neither keeps the process alive, and a
// relay left running ends with it. A relay left behind once held the view
// job open until its 30-minute limit, and hid which test had failed.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";

const here = new URL("./sdk-browser/", import.meta.url);
const relayModule = new URL("relay.mjs", here).href;
const serverModule = new URL("server.mjs", here).href;

/** Runs `source` as an ES module in its own node process, for at most 15 s. */
const run = (source) =>
  spawnSync(process.execPath, ["--input-type=module", "-e", source], {
    encoding: "utf8",
    timeout: 15000,
  });

/** Whether the process `pid` is still running. */
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

test("a relay a test never stops neither keeps its process alive nor outlives it", () => {
  const dir = mkdtempSync(join(tmpdir(), "sdk-browser-cleanup-"));
  // A relay that says where it listens and then runs until it is killed.
  const fake = join(dir, "relay.mjs");
  writeFileSync(
    fake,
    'console.log("listening on ws://127.0.0.1:1");\nsetInterval(() => {}, 1000);\n',
  );
  const pidFile = join(dir, "pid");
  const ran = run(`
    import { writeFileSync } from "node:fs";
    import { startRelayWith } from ${JSON.stringify(relayModule)};
    const relay = await startRelayWith(process.execPath, [${JSON.stringify(fake)}]);
    writeFileSync(${JSON.stringify(pidFile)}, String(relay.pid));
  `);
  assert.equal(ran.error?.code, undefined, "the process did not end");
  assert.equal(ran.status, 0, ran.stderr);
  const pid = Number(readFileSync(pidFile, "utf8"));
  assert.ok(pid > 0, "no relay was started");
  // The relay ends with the process that started it, at once or shortly.
  const until = Date.now() + 5000;
  while (alive(pid) && Date.now() < until) {
    spawnSync("sleep", ["0.1"]);
  }
  assert.equal(alive(pid), false, "the relay outlived its process");
});

test("a server a test never closes does not keep its process alive", () => {
  const ran = run(`
    import { startServer } from ${JSON.stringify(serverModule)};
    const server = await startServer({ port: 0, dist: ${JSON.stringify(pathToFileURL(tmpdir()).pathname)} });
    if (!server.url) throw new Error("no url");
  `);
  assert.equal(ran.error?.code, undefined, "the process did not end");
  assert.equal(ran.status, 0, ran.stderr);
});
