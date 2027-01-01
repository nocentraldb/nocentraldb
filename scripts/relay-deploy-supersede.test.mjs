// Runs the supersede step of .github/workflows/relay-deploy.yml (NOC-1107)
// against a stand-in for `gh`, which answers the REST calls from a fixed
// state and records each cancel. A newer deploy cancels the older runs on
// main whose deploy is pending or waiting for approval, the pending ones
// first; it reads each deploy job again just before the cancel, so a run
// the owner approved meanwhile is left alone, and it never touches a run
// that is not older than its own. A failing API call fails the step, which
// the deploy tolerates (scripts/relay-deploy-workflow.test.mjs).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const workflow = parse(
  readFileSync(join(root, ".github/workflows/relay-deploy.yml"), "utf8"),
);
const [step] = workflow.jobs.supersede.steps;

const dirs = [];
after(() => {
  for (const dir of dirs) rmSync(dir, { recursive: true, force: true });
});

/** The stand-in for `gh api`: answers from FAKE_STATE, records cancels in FAKE_LOG. */
const FAKE_GH = `#!/usr/bin/env node
const { readFileSync, appendFileSync } = require("node:fs");
const { spawnSync } = require("node:child_process");
const state = JSON.parse(readFileSync(process.env.FAKE_STATE, "utf8"));
const args = process.argv.slice(2);
if (state.fail) {
  console.error("HTTP 502: the API failed");
  process.exit(1);
}
if (args[0] !== "api") process.exit(2);
if (args[1] === "-X" && args[2] === "POST") {
  const id = args[3].match(/actions\\/runs\\/(\\d+)\\/cancel$/)[1];
  appendFileSync(process.env.FAKE_LOG, "cancel " + id + "\\n");
  process.exit(0);
}
const path = args[1];
const jq = args[args.indexOf("--jq") + 1];
let body;
const runs = path.match(/actions\\/workflows\\/relay-deploy\\.yml\\/runs\\?branch=main&status=(\\w+)/);
const jobs = path.match(/actions\\/runs\\/(\\d+)\\/jobs/);
if (runs) {
  body = { workflow_runs: state.runs.filter((run) => run.status === runs[1]) };
} else if (jobs) {
  body = { jobs: [{ name: "build", status: "completed" }, { name: "deploy", status: state.deploy[jobs[1]] }] };
} else {
  process.exit(3);
}
const out = spawnSync("jq", ["-r", jq], { input: JSON.stringify(body), encoding: "utf8" });
process.stdout.write(out.stdout);
process.exit(out.status);
`;

/** Runs the step as run number `number` against `state`; its status, output and the cancels, in order. */
function supersede(state, number = 10) {
  const dir = mkdtempSync(join(tmpdir(), "relay-deploy-supersede-"));
  dirs.push(dir);
  writeFileSync(join(dir, "gh"), FAKE_GH);
  chmodSync(join(dir, "gh"), 0o755);
  writeFileSync(join(dir, "state.json"), JSON.stringify(state));
  writeFileSync(join(dir, "log"), "");
  const result = spawnSync("bash", ["-c", step.run], {
    encoding: "utf8",
    env: {
      PATH: `${dir}:${process.env.PATH}`,
      FAKE_STATE: join(dir, "state.json"),
      FAKE_LOG: join(dir, "log"),
      GH_TOKEN: "unused",
      REPO: "nocentraldb/nocentraldb",
      RUN_NUMBER: String(number),
    },
  });
  const cancels = readFileSync(join(dir, "log"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => Number(line.split(" ")[1]));
  return { status: result.status, out: result.stdout + result.stderr, cancels };
}

test("the older pending runs are cancelled first, then the waiting one", () => {
  const { status, out, cancels } = supersede({
    runs: [
      { id: 104, run_number: 4, status: "waiting" },
      { id: 106, run_number: 6, status: "pending" },
      { id: 107, run_number: 7, status: "pending" },
    ],
    deploy: { 104: "waiting", 106: "pending", 107: "pending" },
  });
  assert.equal(status, 0, out);
  assert.deepEqual(cancels, [106, 107, 104]);
  assert.match(out, /Cancelled run 104, whose deploy was waiting/);
});

test("a run whose deploy the owner approved meanwhile is left alone", () => {
  // The list still shows it waiting; the read just before the cancel shows
  // its deploy running.
  const { status, out, cancels } = supersede({
    runs: [
      { id: 104, run_number: 4, status: "waiting" },
      { id: 105, run_number: 5, status: "pending" },
    ],
    deploy: { 104: "in_progress", 105: "queued" },
  });
  assert.equal(status, 0, out);
  assert.deepEqual(cancels, []);
});

test("no run that is not older than this one is cancelled", () => {
  const { status, out, cancels } = supersede(
    {
      runs: [
        { id: 109, run_number: 9, status: "waiting" },
        { id: 110, run_number: 10, status: "pending" },
        { id: 111, run_number: 11, status: "pending" },
      ],
      deploy: { 109: "waiting", 110: "pending", 111: "pending" },
    },
    10,
  );
  assert.equal(status, 0, out);
  assert.deepEqual(cancels, [109]);
});

test("with nothing older pending or waiting, nothing is cancelled", () => {
  const { status, out, cancels } = supersede({ runs: [], deploy: {} });
  assert.equal(status, 0, out);
  assert.deepEqual(cancels, []);
});

test("a failing API call fails the step, so that it shows red", () => {
  const { status, cancels } = supersede({ fail: true, runs: [], deploy: {} });
  assert.notEqual(status, 0);
  assert.deepEqual(cancels, []);
});
