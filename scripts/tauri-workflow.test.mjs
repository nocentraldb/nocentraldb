// Asserts .github/workflows/tauri.yml (NOC-672; RFC 0020, "Testing on
// Linux, macOS and Windows"): the Tauri plugin runs on ubuntu-24.04,
// macos-latest and windows-latest, each to the end whatever the others do;
// each runs the plugin's tests, the bridge's native sessions and the test
// app in the platform's WebView; Linux installs WebKitGTK, Xvfb and GNOME
// Keyring and also runs the app without a Secret Service; the workflow runs
// on pull requests that touch the plugin, the bridge or the SDK, and on
// main; it reads the repository only; and every action is pinned by SHA.
// The native file store's directory tests run on Windows and macOS too,
// where a rename behaves otherwise than on Linux (NOC-1087).
// Each check also rejects its mutants (scripts/lib/workflow-checks.mjs).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const WORKFLOW = ".github/workflows/tauri.yml";
const text = existsSync(join(root, WORKFLOW))
  ? readFileSync(join(root, WORKFLOW), "utf8")
  : null;

const PLATFORMS = ["ubuntu-24.04", "macos-latest", "windows-latest"];
/** The runner each matrix entry names, as the workflow writes it. */
const MATRIX_OS = ["$", "{{ matrix.os }}"].join("");
const PLUGIN_TESTS = "cargo test --locked -p tauri-plugin-nocentraldb";
const BRIDGE_TESTS =
  "cargo test --locked -p nocentraldb --features bridge --lib bridge::tests::shared";
const APP = "node crates/tauri-plugin-nocentraldb/tests/app/run.mjs";
const FILE_STORE =
  "cargo test --locked -p ncdb-core --test file_store_directory";
const PATHS = [
  "crates/tauri-plugin-nocentraldb/**",
  "crates/nocentraldb/**",
  "packages/sdk/**",
  ".github/workflows/tauri.yml",
];

const job = (ctx) => {
  assert.ok(ctx.workflow, `${WORKFLOW} is missing`);
  const plugin = ctx.workflow.jobs?.plugin;
  assert.ok(plugin, `${WORKFLOW} has no job plugin`);
  return plugin;
};

const runs = (ctx) =>
  (job(ctx).steps ?? []).flatMap((step) =>
    (step.run ?? "").split("\n").map((line) => line.trim()),
  );

/** The step that runs `command`. */
const stepOf = (ctx, command) =>
  (job(ctx).steps ?? []).find((step) =>
    (step.run ?? "").split("\n").some((line) => line.trim() === command),
  );

runWorkflowChecks({
  files: { workflow: text === null ? null : parse(text) },
  clone: (files) => structuredClone(files),
  checks: [
    {
      name: "the plugin runs on Linux, macOS and Windows, each to the end",
      check: (ctx) => {
        const plugin = job(ctx);
        assert.deepEqual(plugin.strategy?.matrix?.os, PLATFORMS);
        assert.equal(plugin["runs-on"], MATRIX_OS);
        assert.equal(plugin.strategy?.["fail-fast"], false);
        assert.ok(plugin["timeout-minutes"] > 0, "the job has no time limit");
      },
      mutants: {
        "no Windows": (ctx) => {
          ctx.workflow.jobs.plugin.strategy.matrix.os = PLATFORMS.slice(0, 2);
        },
        "one runner": (ctx) => {
          ctx.workflow.jobs.plugin["runs-on"] = "ubuntu-24.04";
        },
        "fail fast": (ctx) => {
          ctx.workflow.jobs.plugin.strategy["fail-fast"] = true;
        },
        "no time limit": (ctx) => {
          delete ctx.workflow.jobs.plugin["timeout-minutes"];
        },
      },
    },
    {
      name: "each platform runs the plugin's tests, the bridge's sessions and the test app",
      check: (ctx) => {
        for (const command of [PLUGIN_TESTS, BRIDGE_TESTS, APP]) {
          assert.ok(runs(ctx).includes(command), `no step runs ${command}`);
          assert.equal(
            stepOf(ctx, command).if,
            undefined,
            `${command} runs on one platform only`,
          );
        }
      },
      mutants: {
        "no app": (ctx) => {
          ctx.workflow.jobs.plugin.steps =
            ctx.workflow.jobs.plugin.steps.filter(
              (step) => step.run?.trim() !== APP,
            );
        },
        "the app on Linux only": (ctx) => {
          stepOf(ctx, APP).if = "runner.os == 'Linux'";
        },
        "no plugin tests": (ctx) => {
          const step = stepOf(ctx, PLUGIN_TESTS);
          step.run = step.run.replace(PLUGIN_TESTS, "true");
        },
      },
    },
    {
      name: "Windows and macOS run the native file store's directory tests",
      check: (ctx) => {
        const step = stepOf(ctx, FILE_STORE);
        assert.ok(step, `no step runs ${FILE_STORE}`);
        assert.equal(
          step.if,
          "runner.os != 'Linux'",
          "the file store's tests run on Windows and macOS, as gates run them on Linux",
        );
      },
      mutants: {
        "no file store tests": (ctx) => {
          ctx.workflow.jobs.plugin.steps =
            ctx.workflow.jobs.plugin.steps.filter(
              (step) => step.run?.trim() !== FILE_STORE,
            );
        },
        "on Linux only": (ctx) => {
          stepOf(ctx, FILE_STORE).if = "runner.os == 'Linux'";
        },
      },
    },
    {
      name: "Linux installs the WebView, a display and a Secret Service, and runs without one too",
      check: (ctx) => {
        const install = (job(ctx).steps ?? []).find((step) =>
          step.run?.includes("apt-get install"),
        );
        assert.ok(install, "no step installs the system libraries");
        assert.equal(install.if, "runner.os == 'Linux'");
        for (const name of ["libwebkit2gtk-4.1-dev", "xvfb", "gnome-keyring"]) {
          assert.ok(install.run.includes(name), `${name} is not installed`);
        }
        const without = stepOf(ctx, `${APP} --no-keystore`);
        assert.ok(without, "the app never runs without a Secret Service");
        assert.equal(without.if, "runner.os == 'Linux'");
      },
      mutants: {
        "no keyring": (ctx) => {
          const step = ctx.workflow.jobs.plugin.steps.find((s) =>
            s.run?.includes("apt-get install"),
          );
          step.run = step.run.replace("gnome-keyring", "");
        },
        "no run without a keystore": (ctx) => {
          ctx.workflow.jobs.plugin.steps =
            ctx.workflow.jobs.plugin.steps.filter(
              (step) => !step.run?.includes("--no-keystore"),
            );
        },
      },
    },
    {
      name: "it runs on pull requests that touch the plugin, the bridge or the SDK, and on main",
      check: (ctx) => {
        const on = ctx.workflow?.on ?? {};
        for (const path of PATHS) {
          assert.ok(
            on.pull_request?.paths?.includes(path),
            `pull requests on ${path} do not run it`,
          );
        }
        assert.deepEqual(on.push?.branches, ["main"]);
      },
      mutants: {
        "not on the SDK": (ctx) => {
          ctx.workflow.on.pull_request.paths =
            ctx.workflow.on.pull_request.paths.filter(
              (path) => path !== "packages/sdk/**",
            );
        },
        "not on main": (ctx) => {
          delete ctx.workflow.on.push;
        },
      },
    },
    {
      name: "it reads the repository only, and every action is pinned by SHA",
      check: (ctx) => {
        assert.deepEqual(ctx.workflow?.permissions, { contents: "read" });
        for (const step of job(ctx).steps ?? []) {
          if (step.uses) {
            assert.match(
              step.uses,
              /@[0-9a-f]{40}$/,
              `${step.uses} is not pinned by SHA`,
            );
          }
        }
      },
      mutants: {
        writes: (ctx) => {
          ctx.workflow.permissions = { contents: "write" };
        },
        "a tag": (ctx) => {
          ctx.workflow.jobs.plugin.steps[0].uses = "actions/checkout@v7";
        },
      },
    },
  ],
});
