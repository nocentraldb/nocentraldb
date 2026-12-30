// Asserts the caches of the three parts of .github/workflows/ci.yml: moon's
// task cache is never cached or restored, each part keeps its own bounded
// Cargo cache, and the pnpm store is keyed on its inputs. The other rules of
// the workflow are in scripts/ci-workflow.test.mjs, which says how the checks
// and their mutants work.
import assert from "node:assert/strict";
import {
  CARGO_KEY,
  caches,
  cargoStep,
  clone,
  gh,
  LAST_RUNS,
  load,
  PNPM_KEY,
  pnpmStep,
  STEPS,
  steps,
  WORK_JOBS,
} from "./lib/ci-workflow.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

/** The restore step's id, which the save reads its cache-hit output from. */
const CARGO_STEP_ID = "cargo-cache";
// `success()` is implied: a failed or cancelled gate saves nothing.
const CARGO_SAVE_IF = gh(
  `github.event_name == 'push' && steps.${CARGO_STEP_ID}.outputs.cache-hit != 'true'`,
);

const checks = [
  {
    name: "never caches or restores moon's task cache",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        for (const cache of caches(ctx, job)) {
          for (const path of cache.paths) {
            assert.doesNotMatch(path, /(^|\/)\.moon(\/|$)/, cache.name);
          }
        }
      }
    },
    mutants: {
      "caches .moon/cache": (ctx) =>
        ctx.doc.addIn(STEPS, {
          uses: steps(ctx).find((step) =>
            step.uses?.startsWith("actions/cache@"),
          ).uses,
          with: { path: ".moon/cache", key: "moon" },
        }),
    },
  },
  {
    name: "bounds each part's Cargo target cache: its own exact key, no restore-keys fallback",
    check: (ctx) => {
      // An entry is saved only on a key miss, so it holds at most one build
      // per job, toolchain, lockfile and root manifest. A restore-keys
      // fallback would seed every new entry with the previous target/ and
      // let it grow.
      for (const job of WORK_JOBS) {
        const cargo = caches(ctx, job).filter((cache) =>
          cache.paths.includes("target"),
        );
        assert.deepEqual(
          cargo.map((cache) => cache.action),
          ["restore", "save"],
          `${job}: one step restores target/, one saves it`,
        );
        for (const cache of cargo) {
          assert.equal(cache.with.key, CARGO_KEY, job);
          assert.equal(cache.with["restore-keys"], undefined, job);
        }
      }
    },
    mutants: {
      "adds a restore-keys fallback": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "restore-keys"],
          "cargo-",
        ),
      "keys on the toolchain only": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml')")}`,
        ),
      "leaves the profiles in Cargo.toml out of the key": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("github.job")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock')")}`,
        ),
      "shares one Cargo cache between the parts": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("hashFiles('rust-toolchain.toml', 'Cargo.lock', 'Cargo.toml')")}`,
        ),
      "saves under another key": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx, "save"), "with", "key"],
          `cargo-${gh("runner.os")}-${gh("github.job")}`,
        ),
      "caches target/ twice": (ctx) =>
        ctx.doc.addIn(STEPS, structuredClone(steps(ctx)[cargoStep(ctx)])),
    },
  },
  {
    // GitHub keeps 10 GB of caches per repository and evicts the least
    // recently used entries beyond it. An entry saved by a pull request can
    // be restored only by that pull request, yet one pull request's three
    // Cargo entries came to about 8.25 GB and evicted main's (NOC-877). So
    // pull requests and merge-queue runs only restore, from main's entries,
    // and only a push to main saves, after its gate passed and only on a miss.
    name: "only a push to main saves the Cargo cache, after its part of the gate, the same paths it restores",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        const cargo = caches(ctx, job).filter((cache) =>
          cache.paths.includes("target"),
        );
        const restore = cargo.find((cache) => cache.action === "restore");
        const save = cargo.find((cache) => cache.action === "save");
        assert.ok(restore, `${job}: no step restores target/`);
        assert.ok(save, `${job}: no step saves target/`);
        assert.equal(restore.id, CARGO_STEP_ID, job);
        assert.equal(save.if, CARGO_SAVE_IF, job);
        assert.deepEqual(save.paths, restore.paths, job);
        assert.equal(save.index, steps(ctx, job).length - 1, job);
        const last = LAST_RUNS[job];
        assert.deepEqual(
          steps(ctx, job)
            .slice(save.index - last.length, save.index)
            .map((step) => step.run),
          last,
          job,
        );
      }
    },
    mutants: {
      "restores and saves on every ref": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx), "uses"],
          steps(ctx)[cargoStep(ctx)].uses.replace("/restore@", "@"),
        ),
      "drops the save": (ctx) =>
        ctx.doc.deleteIn([...STEPS, cargoStep(ctx, "save")]),
      "saves on pull requests": (ctx) =>
        ctx.doc.deleteIn([...STEPS, cargoStep(ctx, "save"), "if"]),
      "saves in the merge queue": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx, "save"), "if"],
          CARGO_SAVE_IF.replace(
            "github.event_name == 'push'",
            "github.event_name != 'pull_request'",
          ),
        ),
      "saves over an exact hit": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx, "save"), "if"],
          gh("github.event_name == 'push'"),
        ),
      "saves when the gate failed": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx, "save"), "if"],
          CARGO_SAVE_IF.replace("${{ ", "${{ always() && "),
        ),
      "saves before the gate ran": (ctx) => {
        const seq = ctx.doc.getIn(STEPS, true);
        const save = seq.items.splice(cargoStep(ctx, "save"), 1)[0];
        seq.items.splice(seq.items.length - 1, 0, save);
      },
      "saves without the registry": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, cargoStep(ctx, "save"), "with", "path"],
          "target\n",
        ),
    },
  },
  {
    name: "keys the pnpm store cache on .prototools and pnpm-lock.yaml",
    check: (ctx) => {
      for (const job of WORK_JOBS) {
        const store = caches(ctx, job).filter((cache) =>
          cache.with.key.startsWith("pnpm-"),
        );
        assert.equal(store.length, 1, `${job}: one pnpm store cache`);
        assert.equal(store[0].with.key, PNPM_KEY, job);
      }
    },
    mutants: {
      "keys on the lockfile only": (ctx) =>
        ctx.doc.setIn(
          [...STEPS, pnpmStep(ctx), "with", "key"],
          `pnpm-${gh("runner.os")}-${gh("hashFiles('pnpm-lock.yaml')")}`,
        ),
    },
  },
];

runWorkflowChecks({ files: load(), clone, checks });
