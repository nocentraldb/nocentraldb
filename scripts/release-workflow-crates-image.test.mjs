// Asserts how publish-crates in .github/workflows/release.yml builds the
// crates in our own image (NOC-699, owner 2026-11-30): the image of
// .github/images/tauri-build, which holds WebKitGTK 4.1 for
// tauri-plugin-nocentraldb, pinned by digest and pulled with a short timeout
// and one retry. Only the verification (crates-publish --verify-only) runs
// cargo in it, through scripts/release/cargo-in-image.sh as
// CRATES_PUBLISH_CARGO; the crates.io token is fetched after it and the
// publish (cargo publish --no-verify) runs on the runner, so no token reaches
// the container. Nothing in release.yml installs from apt (NOC-221).
//
// Every check also rejects its mutants (scripts/lib/workflow-checks.mjs).
import assert from "node:assert/strict";
import {
  clone,
  gh,
  job,
  load,
  stepAt,
  stepsOf,
  usesAction,
  workflow,
} from "./lib/release-workflow.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const CRATES = ["jobs", "publish-crates"];
const IMAGE = /^ghcr\.io\/nocentraldb\/tauri-build@sha256:[0-9a-f]{64}$/;
const WRAPPER = "scripts/release/cargo-in-image.sh";
const isAuth = usesAction("rust-lang/crates-io-auth-action");

const steps = (ctx) => stepsOf(ctx, "publish-crates");
const at = (ctx, pred) => stepAt(ctx, "publish-crates", pred);
const runOf = (step) => String(step.run ?? "");
const verifyAt = (ctx) => at(ctx, (s) => runOf(s).includes("--verify-only"));
const publishAt = (ctx) =>
  at(
    ctx,
    (s) =>
      runOf(s).includes("crates-publish.mjs") &&
      !runOf(s).includes("--verify-only"),
  );
const pullAt = (ctx) => at(ctx, (s) => runOf(s).includes("docker pull"));

const checks = [
  {
    name: "publish-crates names our image, pinned by digest",
    check: (ctx) => {
      const image = job(ctx, "publish-crates").env?.TAURI_BUILD_IMAGE;
      assert.equal(typeof image, "string", "env.TAURI_BUILD_IMAGE is not set");
      assert.match(image, IMAGE);
    },
    mutants: {
      "no digest": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "env", "TAURI_BUILD_IMAGE"],
          "ghcr.io/nocentraldb/tauri-build:latest",
        ),
      "another image": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "env", "TAURI_BUILD_IMAGE"],
          `docker.io/someone/tauri@sha256:${"0".repeat(64)}`,
        ),
      "no image": (ctx) =>
        ctx.doc.deleteIn([...CRATES, "env", "TAURI_BUILD_IMAGE"]),
    },
  },
  {
    name: "the image is pulled with a short timeout and one retry, before the verification",
    check: (ctx) => {
      const pull = steps(ctx)[pullAt(ctx)];
      assert.ok(
        Number.isInteger(pull["timeout-minutes"]) &&
          pull["timeout-minutes"] <= 10,
        "the pull step has no short timeout-minutes",
      );
      assert.match(
        runOf(pull),
        /timeout \d+s? docker pull "\$TAURI_BUILD_IMAGE"/,
      );
      assert.match(runOf(pull), /for attempt in 1 2\b/);
      assert.ok(pullAt(ctx) < verifyAt(ctx), "pulls after the verification");
    },
    mutants: {
      "no step timeout": (ctx) =>
        ctx.doc.deleteIn([...CRATES, "steps", pullAt(ctx), "timeout-minutes"]),
      "no retry": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "steps", pullAt(ctx), "run"],
          'timeout 240 docker pull "$TAURI_BUILD_IMAGE"',
        ),
      "no timeout on the pull": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "steps", pullAt(ctx), "run"],
          runOf(steps(ctx)[pullAt(ctx)]).replace(
            /timeout \d+s? docker pull/,
            "docker pull",
          ),
        ),
      "no pull": (ctx) => ctx.doc.deleteIn([...CRATES, "steps", pullAt(ctx)]),
    },
  },
  {
    name: "only the verification runs cargo in the image, and no token reaches it",
    check: (ctx) => {
      const all = steps(ctx);
      const verify = all[verifyAt(ctx)];
      assert.equal(verify.env?.CRATES_PUBLISH_CARGO, WRAPPER);
      assert.equal(
        Object.keys(verify.env ?? {}).length,
        1,
        "the verification gets more than the wrapper",
      );
      assert.ok(
        verifyAt(ctx) < at(ctx, isAuth),
        "the token exists before the verification",
      );
      const publish = all[publishAt(ctx)];
      assert.equal(publish.env?.CRATES_PUBLISH_CARGO, undefined);
      assert.equal(
        job(ctx, "publish-crates").env?.CRATES_PUBLISH_CARGO,
        undefined,
      );
      // No other step runs a container: the pull only fetches the image.
      for (const step of all)
        assert.doesNotMatch(runOf(step), /docker run/, runOf(step));
    },
    mutants: {
      "verifies on the runner": (ctx) =>
        ctx.doc.deleteIn([...CRATES, "steps", verifyAt(ctx), "env"]),
      "publishes through the image": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "steps", publishAt(ctx), "env", "CRATES_PUBLISH_CARGO"],
          WRAPPER,
        ),
      "the whole job through the image": (ctx) =>
        ctx.doc.setIn([...CRATES, "env", "CRATES_PUBLISH_CARGO"], WRAPPER),
      "hands the verification the token": (ctx) =>
        ctx.doc.setIn(
          [...CRATES, "steps", verifyAt(ctx), "env", "CARGO_REGISTRY_TOKEN"],
          gh("steps.crates-io-auth.outputs.token"),
        ),
      "a step runs the image itself": (ctx) =>
        ctx.doc.addIn([...CRATES, "steps"], {
          run: 'docker run --rm "$TAURI_BUILD_IMAGE" cargo build',
        }),
    },
  },
  {
    name: "nothing in release.yml installs from apt",
    check: (ctx) => {
      for (const [id, j] of Object.entries(workflow(ctx).jobs ?? {}))
        for (const step of j.steps ?? [])
          assert.doesNotMatch(
            runOf(step),
            /\bapt(-get)?\b/,
            `${id}: ${runOf(step)}`,
          );
    },
    mutants: {
      "apt in publish-crates": (ctx) =>
        ctx.doc.addIn([...CRATES, "steps"], {
          run: "sudo apt-get install -y libwebkit2gtk-4.1-dev",
        }),
      "apt in build": (ctx) =>
        ctx.doc.addIn(["jobs", "build", "steps"], {
          run: "sudo apt install -y libgtk-3-dev",
        }),
    },
  },
];

runWorkflowChecks({ files: load(), clone, checks });
