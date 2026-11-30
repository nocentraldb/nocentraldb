// Asserts .github/workflows/tauri-build-image.yml and the Dockerfile it
// builds, .github/images/tauri-build/Dockerfile (NOC-699, owner 2026-11-30):
// the image holds the WebKitGTK 4.1 headers and the other system libraries a
// Tauri 2 crate needs to build on Linux, so that publish-crates in
// release.yml can build tauri-plugin-nocentraldb without apt (NOC-221). apt
// runs only here, when the image is built: on a pull request that changes
// it (built and checked, never pushed), on a push to main that changes it
// and by hand on main (built, checked and pushed to ghcr.io). Only the job
// that pushes holds packages: write, and it logs in with the run's own
// token. The base image is pinned by digest and apt reads a dated Ubuntu
// snapshot, so a rebuild installs the same packages. The pushed digest is
// what release.yml pins.
//
// Every check also rejects its mutants (scripts/lib/workflow-checks.mjs).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { gh } from "./lib/release-workflow.mjs";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const WORKFLOW = ".github/workflows/tauri-build-image.yml";
const DOCKERFILE = ".github/images/tauri-build/Dockerfile";
const IMAGE = "ghcr.io/nocentraldb/tauri-build";
const PATHS = [".github/images/tauri-build/**", WORKFLOW];
/** What a Tauri 2 crate needs on Linux (https://v2.tauri.app/start/prerequisites/). */
const PACKAGES = [
  "build-essential",
  "pkg-config",
  "ca-certificates",
  "libwebkit2gtk-4.1-dev",
  "libssl-dev",
  "libxdo-dev",
  "libayatana-appindicator3-dev",
  "librsvg2-dev",
];
const SHA_PIN = /^[\w.-]+\/[\w./-]+@[0-9a-f]{40}$/;

const read = (file) =>
  existsSync(join(root, file)) ? readFileSync(join(root, file), "utf8") : null;

const load = () => {
  const text = read(WORKFLOW);
  return {
    workflow: text === null ? null : parse(text),
    dockerfile: read(DOCKERFILE),
  };
};

const workflow = (ctx) => {
  assert.ok(ctx.workflow, `${WORKFLOW} is missing`);
  return ctx.workflow;
};
const dockerfile = (ctx) => {
  assert.equal(typeof ctx.dockerfile, "string", `${DOCKERFILE} is missing`);
  return ctx.dockerfile;
};
const job = (ctx, id) => {
  const found = workflow(ctx).jobs?.[id];
  assert.ok(found, `${WORKFLOW} has no job ${id}`);
  return found;
};
const runOf = (ctx, id) =>
  (job(ctx, id).steps ?? []).map((s) => s.run ?? "").join("\n");
/** The step of job `id` whose run mentions `text`. */
const stepWith = (ctx, id, text) => {
  const found = (job(ctx, id).steps ?? []).find((s) => s.run?.includes(text));
  assert.ok(found, `job ${id} has no step that runs ${text}`);
  return found;
};
/** The Dockerfile's RUN instructions, continuation lines joined. */
const runInstructions = (ctx) =>
  dockerfile(ctx)
    .replace(/\\\n/g, " ")
    .split("\n")
    .filter((line) => /^RUN\s/.test(line));

runWorkflowChecks({
  files: load(),
  clone: (files) => structuredClone(files),
  checks: [
    {
      name: "the base image is ubuntu:24.04, pinned by digest",
      check: (ctx) => {
        const from = dockerfile(ctx)
          .split("\n")
          .filter((line) => /^FROM\s/i.test(line));
        assert.equal(from.length, 1, "one stage, one FROM");
        assert.match(from[0], /^FROM ubuntu:24\.04@sha256:[0-9a-f]{64}$/);
      },
      mutants: {
        "no digest": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(/@sha256:[0-9a-f]{64}/, "");
        },
        "another release": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(
            "ubuntu:24.04",
            "ubuntu:25.10",
          );
        },
        "a second stage": (ctx) => {
          ctx.dockerfile += "\nFROM debian:bookworm\n";
        },
        "no Dockerfile": (ctx) => {
          ctx.dockerfile = null;
        },
      },
    },
    {
      name: "apt installs WebKitGTK 4.1 and the Tauri build libraries from a dated snapshot",
      check: (ctx) => {
        const text = dockerfile(ctx);
        assert.match(text, /^ARG SNAPSHOT=\d{8}T\d{6}Z$/m, "no dated snapshot");
        const runs = runInstructions(ctx).join("\n");
        const commands = runs.match(/apt-get (?:update|install)[^&\n]*/g) ?? [];
        // Every apt-get reads the snapshot, except the bootstrap of the CA
        // certificates the snapshot's HTTPS needs: that reads the noble
        // release pocket alone, which never changes, and installs only them.
        const offSnapshot = commands.filter(
          (c) => !c.includes('--snapshot "$SNAPSHOT"'),
        );
        assert.equal(
          offSnapshot.length,
          2,
          "one update, one install, off the snapshot",
        );
        assert.match(
          runs,
          /printf 'deb http:\/\/archive\.ubuntu\.com\/ubuntu noble main\\n' > \/tmp\/release-only\/noble\.list/,
        );
        for (const c of offSnapshot) {
          assert.match(
            c,
            /-o Dir::Etc::SourceList=\/tmp\/release-only\/noble\.list/,
            c,
          );
          assert.match(
            c,
            /-o Dir::Etc::SourceParts=\/tmp\/release-only\/none/,
            c,
          );
        }
        const bootstrap = offSnapshot.find((c) =>
          c.startsWith("apt-get install"),
        );
        assert.ok(bootstrap, "no bootstrap install");
        assert.match(bootstrap, /--no-install-recommends ca-certificates\s*$/);
        assert.ok(
          commands.some((c) =>
            c.startsWith('apt-get update --snapshot "$SNAPSHOT"'),
          ),
          "no update from the snapshot",
        );
        const install =
          commands.find((c) =>
            c.startsWith('apt-get install --snapshot "$SNAPSHOT"'),
          ) ?? "";
        assert.match(install, /--no-install-recommends/);
        for (const pkg of PACKAGES)
          assert.ok(
            install.split(/\s+/).includes(pkg),
            `${pkg} is not installed from the snapshot`,
          );
        assert.match(runs, /rm -rf \/var\/lib\/apt\/lists/);
        assert.match(
          text,
          /^LABEL org\.opencontainers\.image\.source="https:\/\/github\.com\/nocentraldb\/nocentraldb"$/m,
          "the package is not linked to the repository",
        );
      },
      mutants: {
        "no snapshot": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replaceAll(
            ' --snapshot "$SNAPSHOT"',
            "",
          );
        },
        "no WebKitGTK": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(" libwebkit2gtk-4.1-dev", "");
        },
        "WebKitGTK 4.0": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(
            "libwebkit2gtk-4.1-dev",
            "libwebkit2gtk-4.0-dev",
          );
        },
        "the bootstrap reads every pocket": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(
            / -o Dir::Etc::SourceParts=\/tmp\/release-only\/none/g,
            "",
          );
        },
        "the bootstrap installs more": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(
            "--no-install-recommends ca-certificates",
            "--no-install-recommends ca-certificates curl",
          );
        },
        "the bootstrap from updates": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(
            "ubuntu noble main",
            "ubuntu noble-updates main",
          );
        },
        "no C compiler": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(" build-essential", "");
        },
        "recommends too": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replaceAll(
            " --no-install-recommends",
            "",
          );
        },
        "no source label": (ctx) => {
          ctx.dockerfile = ctx.dockerfile.replace(/^LABEL .*$/m, "");
        },
      },
    },
    {
      name: "it runs on a change to the image, on main and by hand, never in the merge queue or on a tag",
      check: (ctx) => {
        const on = workflow(ctx).on;
        assert.deepEqual(Object.keys(on).sort(), [
          "pull_request",
          "push",
          "workflow_dispatch",
        ]);
        assert.deepEqual(on.pull_request.paths, PATHS);
        assert.deepEqual(on.push.branches, ["main"]);
        assert.deepEqual(on.push.paths, PATHS);
        assert.equal(on.push.tags, undefined);
      },
      mutants: {
        "on every pull request": (ctx) => {
          delete ctx.workflow.on.pull_request.paths;
        },
        "on every branch": (ctx) => {
          delete ctx.workflow.on.push.branches;
        },
        "on a tag": (ctx) => {
          ctx.workflow.on.push.tags = ["v*"];
        },
        "in the merge queue": (ctx) => {
          ctx.workflow.on.merge_group = { types: ["checks_requested"] };
        },
        "not for the workflow itself": (ctx) => {
          ctx.workflow.on.push.paths = [PATHS[0]];
        },
      },
    },
    {
      name: "a pull request builds and checks the image with contents: read and never pushes",
      check: (ctx) => {
        assert.deepEqual(workflow(ctx).permissions, { contents: "read" });
        const check = job(ctx, "check");
        assert.equal(check.if, "github.event_name == 'pull_request'");
        assert.equal(
          check.permissions,
          undefined,
          "check widens the permissions",
        );
        const run = runOf(ctx, "check");
        assert.match(run, /docker build/);
        assert.match(run, /pkg-config --modversion webkit2gtk-4\.1/);
        assert.doesNotMatch(run, /docker (push|login)/);
      },
      mutants: {
        "packages: write for the whole workflow": (ctx) => {
          ctx.workflow.permissions.packages = "write";
        },
        "packages: write in check": (ctx) => {
          ctx.workflow.jobs.check.permissions = {
            contents: "read",
            packages: "write",
          };
        },
        "check pushes": (ctx) => {
          ctx.workflow.jobs.check.steps.push({ run: 'docker push "$IMAGE:x"' });
        },
        "check does not look for WebKitGTK": (ctx) => {
          for (const s of ctx.workflow.jobs.check.steps)
            if (s.run) s.run = s.run.replace(/pkg-config[^\n]*/, "true");
        },
      },
    },
    {
      name: "only publish, on main, holds packages: write and pushes the checked image with the run's token",
      check: (ctx) => {
        assert.deepEqual(Object.keys(workflow(ctx).jobs).sort(), [
          "check",
          "publish",
        ]);
        assert.equal(workflow(ctx).env?.IMAGE, IMAGE);
        const publish = job(ctx, "publish");
        assert.equal(
          publish.if,
          "github.event_name != 'pull_request' && github.ref == 'refs/heads/main'",
        );
        assert.deepEqual(publish.permissions, {
          contents: "read",
          packages: "write",
        });
        const text = JSON.stringify(publish);
        assert.doesNotMatch(text, /secrets\./, "publish reads a secret");
        const login = stepWith(ctx, "publish", "docker login");
        assert.equal(login.env?.GH_TOKEN, gh("github.token"));
        assert.match(
          login.run,
          /printf '%s' "\$GH_TOKEN" \| docker login ghcr\.io -u "\$GITHUB_ACTOR" --password-stdin/,
        );
        const run = runOf(ctx, "publish");
        // The same check as on a pull request, before the push.
        const checked = run.indexOf("pkg-config --modversion webkit2gtk-4.1");
        assert.ok(checked >= 0, "publish does not check the image");
        assert.ok(
          checked < run.indexOf("docker push"),
          "publish pushes before it checks",
        );
        assert.match(run, /docker push "\$IMAGE:\$GITHUB_SHA"/);
        // The digest to pin in release.yml, in the run's summary.
        const digest = stepWith(ctx, "publish", "RepoDigests");
        assert.match(
          digest.run,
          /GITHUB_STEP_SUMMARY/,
          "no digest in the summary",
        );
      },
      mutants: {
        "publish on any branch": (ctx) => {
          ctx.workflow.jobs.publish.if = "github.event_name != 'pull_request'";
        },
        "publish on a pull request": (ctx) => {
          ctx.workflow.jobs.publish.if = "github.ref == 'refs/heads/main'";
        },
        "a token from a secret": (ctx) => {
          for (const s of ctx.workflow.jobs.publish.steps)
            if (s.env?.GH_TOKEN) s.env.GH_TOKEN = gh("secrets.GHCR_TOKEN");
        },
        "the token on the command line": (ctx) => {
          for (const s of ctx.workflow.jobs.publish.steps)
            if (s.run?.includes("docker login"))
              s.run = 'docker login ghcr.io -u "$GITHUB_ACTOR" -p "$GH_TOKEN"';
        },
        "another image": (ctx) => {
          ctx.workflow.env.IMAGE = "docker.io/someone/tauri-build";
        },
        "a third job": (ctx) => {
          ctx.workflow.jobs.other = { "runs-on": "ubuntu-24.04", steps: [] };
        },
        "pushes without checking": (ctx) => {
          for (const s of ctx.workflow.jobs.publish.steps)
            if (s.run) s.run = s.run.replace(/pkg-config[^\n]*/, "true");
        },
        "no digest in the summary": (ctx) => {
          for (const s of ctx.workflow.jobs.publish.steps)
            if (s.run) s.run = s.run.replaceAll("GITHUB_STEP_SUMMARY", "OTHER");
        },
      },
    },
    {
      name: "every job pins its actions by SHA, has a timeout, and pulls the base with a timeout and one retry",
      check: (ctx) => {
        for (const [id, j] of Object.entries(workflow(ctx).jobs)) {
          assert.ok(
            Number.isInteger(j["timeout-minutes"]) &&
              j["timeout-minutes"] <= 60,
            `${id} has no timeout of at most 60 minutes`,
          );
          for (const s of j.steps ?? [])
            if (s.uses) assert.match(s.uses, SHA_PIN, `${id}: ${s.uses}`);
          const build = stepWith(ctx, id, "docker build");
          assert.match(
            build.run,
            /for attempt in 1 2\b/,
            `${id} does not retry`,
          );
          assert.match(
            build.run,
            /timeout \d+s? docker build/,
            `${id}: no timeout`,
          );
          assert.match(
            build.run,
            /-f \.github\/images\/tauri-build\/Dockerfile/,
          );
        }
      },
      mutants: {
        "no job timeout": (ctx) => {
          delete ctx.workflow.jobs.publish["timeout-minutes"];
        },
        "an action by tag": (ctx) => {
          ctx.workflow.jobs.check.steps[0].uses = "actions/checkout@v7";
        },
        "no retry": (ctx) => {
          for (const s of ctx.workflow.jobs.check.steps)
            if (s.run?.includes("docker build"))
              s.run = s.run.replace(/for attempt in 1 2\b/, "for attempt in 1");
        },
        "no timeout on the build": (ctx) => {
          for (const s of ctx.workflow.jobs.publish.steps)
            if (s.run?.includes("docker build"))
              s.run = s.run.replace(
                /timeout \d+s? docker build/,
                "docker build",
              );
        },
      },
    },
  ],
});
