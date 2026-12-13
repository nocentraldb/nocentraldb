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
  load,
  PNPM_KEY,
  pnpmStep,
  STEPS,
  steps,
  WORK_JOBS,
} from "./lib/ci-workflow.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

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
      // actions/cache saves only on a key miss, so one entry holds at most
      // one build per job, toolchain, lockfile and root manifest. A restore-keys fallback
      // would seed every new entry with the previous target/ and let it grow.
      for (const job of WORK_JOBS) {
        const cargo = caches(ctx, job).filter((cache) =>
          cache.paths.includes("target"),
        );
        assert.equal(cargo.length, 1, `${job}: one step caches target/`);
        assert.equal(cargo[0].with.key, CARGO_KEY, job);
        assert.equal(cargo[0].with["restore-keys"], undefined, job);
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
      "caches target/ twice": (ctx) =>
        ctx.doc.addIn(STEPS, structuredClone(steps(ctx)[cargoStep(ctx)])),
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
