// Asserts how every workflow job installs the toolchain (.prototools: proto,
// then moon, Node and pnpm): it restores ~/.proto from the Actions cache
// under one exact key, derived from .prototools and the install script (which
// pins proto's own version), with no fallback key; it then runs
// scripts/install-toolchain.sh, which downloads nothing when the cache is
// warm, retries a cold download with backoff, and fails naming the host it
// could not reach. No job uses moonrepo/setup-toolchain, which downloads
// proto on every run, before it even looks at its cache.
//
// The workflows are checked by structure, as in the other workflow contract
// tests; the script is checked by running it against fake `curl`, `sleep`
// and `proto` executables. Every check also runs against mutants (a workflow
// or the script with one property removed or changed) and must reject each.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse, parseDocument } from "yaml";
import { runWorkflowChecks } from "./lib/workflow-checks.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (file) => readFileSync(join(root, file), "utf8");
const SCRIPT = "scripts/install-toolchain.sh";

/** The jobs that run pnpm, per workflow: each installs the toolchain. */
const JOBS = {
  // The gate runs in three parallel jobs; the job `gates` only collects
  // their results and runs no pnpm (NOC-714).
  ci: ["gates-core-native", "gates-core-wasm", "gates-other"],
  changes: ["changes"],
  release: [
    "alpha",
    "alpha-npm",
    "verify",
    "build",
    "publish",
    "publish-crates",
    "publish-npm",
    "commit-back",
  ],
  "site-pages": ["build"],
  // The browser jobs (NOC-711): proto's download failed in their setup
  // step four times on 2026-11-30.
  "browser-view": ["view", "long"],
  "browser-storage": ["probe"],
  "browser-storage-pages": ["build"],
};

const load = () => {
  const docs = {};
  for (const name of Object.keys(JOBS)) {
    docs[name] = parseDocument(read(`.github/workflows/${name}.yml`));
    assert.deepEqual(docs[name].errors, [], `${name}.yml does not parse`);
  }
  // Empty when the script is missing, so the checks fail as assertions.
  return {
    docs,
    script: existsSync(join(root, SCRIPT)) ? read(SCRIPT) : "",
    toolchains: parse(read(".moon/toolchains.yml")),
    allWorkflows: Object.fromEntries(
      readdirSync(join(root, ".github/workflows"))
        .filter((file) => file.endsWith(".yml"))
        .map((file) => [
          file.slice(0, -".yml".length),
          read(`.github/workflows/${file}`),
        ]),
    ),
  };
};

const clone = (ctx) => ({
  docs: Object.fromEntries(
    Object.entries(ctx.docs).map(([name, doc]) => [name, doc.clone()]),
  ),
  script: ctx.script,
  toolchains: structuredClone(ctx.toolchains),
  allWorkflows: { ...ctx.allWorkflows },
});

/** A GitHub Actions expression, `${{ … }}`, as the workflow spells it. */
const gh = (expression) => `\${{ ${expression} }}`;

const CACHE_NAME = "Cache the proto toolchain";
const CACHE_PATHS = [
  "~/.proto/bin",
  "~/.proto/shims",
  "~/.proto/tools",
  "~/.proto/plugins",
];
const CACHE_KEY = `proto-${gh("runner.os")}-${gh(`hashFiles('.prototools', '${SCRIPT}')`)}`;
const INSTALL = {
  name: "Install proto and the tools in .prototools",
  run: `bash ${SCRIPT}`,
};

const jobs = (ctx, name) => ctx.docs[name].toJS().jobs;
const steps = (ctx, name, job) => jobs(ctx, name)[job].steps;
const stepPath = (job) => ["jobs", job, "steps"];

/** Every [workflow, job] pair the contract covers. */
const covered = () =>
  Object.entries(JOBS).flatMap(([name, ids]) => ids.map((id) => [name, id]));

/** The index of a job's checkout step. */
const checkoutAt = (ctx, name, job) => {
  const index = steps(ctx, name, job).findIndex((step) =>
    step.uses?.startsWith("actions/checkout@"),
  );
  assert.notEqual(index, -1, `${name}/${job} has no checkout step`);
  return index;
};

/** The step that restores ~/.proto, in place of a step the mutant edits. */
const cacheAt = (ctx, name, job) => checkoutAt(ctx, name, job) + 1;

/** Sets `value` at `path` below step `index` of a job, for the mutants. */
const setStep = (ctx, name, job, index, path, value) =>
  ctx.docs[name].setIn([...stepPath(job), index, ...path], value);

/** Replaces `from` with `to` in the script; the mutant must apply. */
const editScript = (ctx, from, to) => {
  assert.ok(ctx.script.includes(from), `the script has no ${from}`);
  ctx.script = ctx.script.replace(from, to);
};

/** proto's own version, as the script pins it. */
const protoVersion = (script) => {
  const match = /^PROTO_VERSION="(\d+\.\d+\.\d+)"$/m.exec(script);
  assert.ok(match, "the script pins no exact proto version");
  return match[1];
};

/** The release targets the script downloads proto for. */
const TARGETS = [
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-gnu",
  "x86_64-apple-darwin",
  "aarch64-apple-darwin",
];

/** The proto commands a successful install runs, in order. */
const INSTALLS = (version) => ["install", `install proto ${version}`];

/**
 * Runs `script` in a scratch workspace whose PATH holds fake `curl`,
 * `sleep` and (when `warm`) an installed fake `proto`; `moonProto` also
 * installs it as moon's proto in ~/.proto/tools/proto. Unless `published`
 * is false, the downloaded archive has the SHA-256 the script pins.
 * `curlFails` and
 * `installFails` count the failing calls before the first that succeeds.
 * Returns the exit status, the output, and what each fake recorded.
 */
const runScript = (
  script,
  {
    warm,
    moonProto = false,
    curlFails = 0,
    installFails = 0,
    published = true,
  },
) => {
  const version = protoVersion(script);
  const dir = mkdtempSync(join(tmpdir(), "install-toolchain-"));
  try {
    const bin = join(dir, "fake-bin");
    const log = join(dir, "log");
    const home = join(dir, "home");
    for (const d of [bin, log, home, join(dir, "repo", "scripts")]) {
      mkdirSync(d, { recursive: true });
    }
    const exe = (path, body) => {
      writeFileSync(path, `#!/usr/bin/env bash\n${body}`);
      chmodSync(path, 0o755);
    };
    const count = (name) =>
      `echo "$*" >> "$FAKE_LOG/${name}"; n=$(wc -l < "$FAKE_LOG/${name}")\n`;
    // The fake proto: reports the pinned version; `install` fails the
    // first installFails times like a download from nodejs.org that 504s.
    const proto = `case "$1" in
--version) echo "proto ${version}" ;;
install)
  ${count("install")}
  if [ "$n" -le ${installFails} ]; then
    echo "Failed to download file from https://nodejs.org/dist/v24.22.2/node-v24.22.2-linux-x64.tar.xz (504 Gateway Timeout)."
    exit 1
  fi ;;
esac
`;
    const archive = join(dir, "archive");
    mkdirSync(join(archive, "proto_cli"), { recursive: true });
    exe(join(archive, "proto_cli", "proto"), proto);
    exe(join(archive, "proto_cli", "proto-shim"), "exit 0\n");
    const tarball = join(dir, "proto.tar.xz");
    const tar = spawnSync("tar", ["-cJf", tarball, "-C", archive, "proto_cli"]);
    assert.equal(tar.status, 0, String(tar.stderr));
    exe(
      join(bin, "curl"),
      `${count("curl")}if [ "$n" -le ${curlFails} ]; then
  echo "curl: (22) The requested URL returned error: 504" >&2
  exit 22
fi
while [ $# -gt 0 ]; do
  case "$1" in --output|-o) out="$2"; shift ;; esac
  shift
done
cp "${tarball}" "$out"
`,
    );
    exe(join(bin, "sleep"), `${count("sleep")}`);
    if (warm) {
      mkdirSync(join(home, ".proto", "bin"), { recursive: true });
      exe(join(home, ".proto", "bin", "proto"), proto);
    }
    if (moonProto) {
      const tools = join(home, ".proto", "tools", "proto", version);
      mkdirSync(tools, { recursive: true });
      exe(join(tools, "proto"), proto);
    }
    // A `published` archive is one whose SHA-256 the script pins: the
    // fake archive's hash takes the place of every pinned one. Otherwise
    // the script runs as committed, and the fake archive does not match.
    const hash = createHash("sha256")
      .update(readFileSync(tarball))
      .digest("hex");
    writeFileSync(
      join(dir, "repo", SCRIPT),
      published ? script.replace(/\b[0-9a-f]{64}\b/g, hash) : script,
    );
    const githubPath = join(dir, "github-path");
    const githubEnv = join(dir, "github-env");
    writeFileSync(githubPath, "");
    writeFileSync(githubEnv, "");
    const result = spawnSync("bash", [join(dir, "repo", SCRIPT)], {
      cwd: join(dir, "repo"),
      encoding: "utf8",
      env: {
        PATH: `${bin}:/usr/bin:/bin`,
        HOME: home,
        FAKE_LOG: log,
        GITHUB_PATH: githubPath,
        GITHUB_ENV: githubEnv,
      },
    });
    const lines = (name) =>
      existsSync(join(log, name))
        ? readFileSync(join(log, name), "utf8").split("\n").filter(Boolean)
        : [];
    return {
      status: result.status,
      output: `${result.stdout}${result.stderr}`,
      curl: lines("curl"),
      sleep: lines("sleep"),
      install: lines("install"),
      githubPath: readFileSync(githubPath, "utf8"),
      githubEnv: readFileSync(githubEnv, "utf8"),
      installed: existsSync(join(home, ".proto", "bin", "proto")),
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
};

const checks = [
  {
    // GitHub does not redirect an action of a renamed organisation, and
    // moonrepo renamed itself titon on 2026-12-28 (NOC-1068).
    name: "no workflow uses an action under moonrepo's old name",
    check: (ctx) => {
      for (const [name, text] of Object.entries(ctx.allWorkflows)) {
        assert.doesNotMatch(text, /uses:\s*moonrepo\//, `${name}.yml`);
      }
    },
    mutants: {
      "tauri.yml goes back to moonrepo/setup-toolchain": (ctx) => {
        ctx.allWorkflows.tauri = ctx.allWorkflows.tauri.replace(
          "titon/setup-toolchain@",
          "moonrepo/setup-toolchain@",
        );
      },
    },
  },
  {
    name: "no workflow uses moonrepo/setup-toolchain",
    check: (ctx) => {
      for (const [name, doc] of Object.entries(ctx.docs)) {
        for (const [id, job] of Object.entries(doc.toJS().jobs)) {
          for (const step of job.steps ?? []) {
            assert.doesNotMatch(
              String(step.uses ?? ""),
              /^(moonrepo|titon)\/setup-toolchain@/,
              `${name}/${id}`,
            );
          }
        }
      }
    },
    mutants: {
      "the release build job goes back to setup-toolchain": (ctx) =>
        setStep(
          ctx,
          "release",
          "build",
          cacheAt(ctx, "release", "build"),
          ["uses"],
          "moonrepo/setup-toolchain@261c62cb5b0f580c7be7c8cd0f023a2e96756095",
        ),
    },
  },
  {
    name: "every job that runs pnpm is one the contract covers",
    check: (ctx) => {
      for (const [name, ids] of Object.entries(JOBS)) {
        const usesPnpm = Object.entries(jobs(ctx, name))
          .filter(([, job]) =>
            (job.steps ?? []).some((step) => /\bpnpm\b/.test(step.run ?? "")),
          )
          .map(([id]) => id);
        assert.deepEqual(usesPnpm.sort(), [...ids].sort(), name);
      }
    },
    mutants: {
      "ci adds a job that runs pnpm": (ctx) =>
        ctx.docs.ci.setIn(["jobs", "lint"], {
          "runs-on": "ubuntu-latest",
          steps: [{ run: "pnpm install --frozen-lockfile" }],
        }),
    },
  },
  {
    // A warm cache needs no request to proto's download host. The key is
    // exact and there are no restore-keys: a fallback would restore a
    // toolchain that .prototools no longer pins, the same rule as the Cargo
    // cache in ci.yml.
    name: "every job restores ~/.proto right after its checkout, under one exact key, with no fallback",
    check: (ctx) => {
      for (const [name, job] of covered()) {
        const all = steps(ctx, name, job);
        const checkout = all[checkoutAt(ctx, name, job)];
        const cache = all[cacheAt(ctx, name, job)];
        const where = `${name}/${job}`;
        assert.equal(cache?.name, CACHE_NAME, where);
        assert.match(String(cache.uses), /^actions\/cache@/, where);
        assert.deepEqual(
          String(cache.with?.path ?? "")
            .split("\n")
            .map((path) => path.trim())
            .filter(Boolean),
          CACHE_PATHS,
          where,
        );
        assert.equal(cache.with.key, CACHE_KEY, where);
        assert.deepEqual(
          Object.keys(cache.with).sort(),
          ["key", "path"],
          where,
        );
        assert.equal(cache.if, checkout.if, `${where}: its condition`);
      }
    },
    mutants: {
      "ci adds a restore-keys fallback": (ctx) =>
        setStep(
          ctx,
          "ci",
          "gates-other",
          cacheAt(ctx, "ci", "gates-other"),
          ["with", "restore-keys"],
          "proto-",
        ),
      "changes keys on .prototools without the script": (ctx) =>
        setStep(
          ctx,
          "changes",
          "changes",
          cacheAt(ctx, "changes", "changes"),
          ["with", "key"],
          `proto-${gh("runner.os")}-${gh("hashFiles('.prototools')")}`,
        ),
      "the publish job drops its cache step": (ctx) =>
        ctx.docs.release.deleteIn([
          ...stepPath("publish"),
          cacheAt(ctx, "release", "publish"),
        ]),
      "verify caches all of ~/.proto": (ctx) =>
        setStep(
          ctx,
          "release",
          "verify",
          cacheAt(ctx, "release", "verify"),
          ["with", "path"],
          "~/.proto",
        ),
      "alpha restores the cache when its guard skips the job": (ctx) =>
        ctx.docs.release.deleteIn([
          ...stepPath("alpha"),
          cacheAt(ctx, "release", "alpha"),
          "if",
        ]),
    },
  },
  {
    name: "every job installs the toolchain with the script, right after the cache",
    check: (ctx) => {
      for (const [name, job] of covered()) {
        const all = steps(ctx, name, job);
        const checkout = all[checkoutAt(ctx, name, job)];
        const { if: condition, ...install } =
          all[cacheAt(ctx, name, job) + 1] ?? {};
        assert.deepEqual(install, INSTALL, `${name}/${job}`);
        assert.equal(condition, checkout.if, `${name}/${job}: its condition`);
      }
    },
    mutants: {
      "ci runs proto install without the retry": (ctx) =>
        setStep(
          ctx,
          "ci",
          "gates-core-wasm",
          cacheAt(ctx, "ci", "gates-core-wasm") + 1,
          ["run"],
          "proto install",
        ),
      "commit-back drops the install step": (ctx) =>
        ctx.docs.release.deleteIn([
          ...stepPath("commit-back"),
          cacheAt(ctx, "release", "commit-back") + 1,
        ]),
    },
  },
  {
    name: "the script pins proto to one exact version",
    check: (ctx) => {
      protoVersion(ctx.script);
    },
    mutants: {
      "installs the latest proto": (ctx) =>
        editScript(
          ctx,
          `PROTO_VERSION="${protoVersion(ctx.script)}"`,
          'PROTO_VERSION="latest"',
        ),
    },
  },
  {
    // moon runs its tasks through the proto in ~/.proto/tools/proto/<v>,
    // for the version .moon/toolchains.yml pins (else its own default), and
    // downloads it on its first task, without retries. The script installs
    // that version, so it is in the cache like every other tool.
    name: "moon runs its tasks with the proto the script pins and installs",
    check: (ctx) => {
      assert.equal(
        ctx.toolchains?.proto?.version,
        protoVersion(ctx.script),
        ".moon/toolchains.yml proto.version",
      );
      assert.ok(
        ctx.script.includes('proto install proto "$PROTO_VERSION"'),
        "the script does not install moon's proto",
      );
    },
    mutants: {
      "moon falls back to its own proto": (ctx) => {
        delete ctx.toolchains.proto;
      },
      "moon pins another proto": (ctx) => {
        ctx.toolchains.proto = { version: "0.62.2" };
      },
    },
  },
  {
    // moon loads each toolchain's plugin from ghcr.io/moonrepo unless the
    // toolchain names its own. moonrepo renamed its GitHub organisation to
    // titon on 2026-12-28, and ghcr.io/moonrepo/* stopped serving, which
    // stopped every gate and release. Each plugin moon loads is pinned to the
    // file of titon's GitHub release of the version moon 2.6.5 loads, whose
    // bytes matched the plugins cached before (NOC-1068).
    name: "moon loads each toolchain's plugin from its GitHub release file",
    check: (ctx) => {
      const pinned = {
        javascript: "javascript_toolchain-v1.3.2/javascript_toolchain.wasm",
        node: "node_toolchain-v1.0.5/node_toolchain.wasm",
        pnpm: "node_depman_toolchain-v1.1.1/node_depman_toolchain.wasm",
        rust: "rust_toolchain-v1.0.12/rust_toolchain.wasm",
      };
      const release = "https://github.com/titon/plugins/releases/download/";
      for (const [toolchain, file] of Object.entries(pinned)) {
        assert.equal(
          ctx.toolchains?.[toolchain]?.plugin,
          release + file,
          `.moon/toolchains.yml ${toolchain}.plugin`,
        );
      }
      for (const [toolchain, settings] of Object.entries(ctx.toolchains)) {
        if (toolchain === "proto") continue;
        assert.ok(
          toolchain in pinned,
          `.moon/toolchains.yml ${toolchain} has no pinned plugin`,
        );
        assert.ok(settings?.plugin, `${toolchain} has no plugin`);
      }
    },
    mutants: {
      "moon loads the JavaScript toolchain from ghcr.io": (ctx) => {
        delete ctx.toolchains.javascript.plugin;
      },
      "moon loads pnpm's toolchain in another version": (ctx) => {
        ctx.toolchains.pnpm = {
          plugin:
            "https://github.com/titon/plugins/releases/download/node_depman_toolchain-v1.1.2/node_depman_toolchain.wasm",
        };
      },
      "a new toolchain loads from ghcr.io": (ctx) => {
        ctx.toolchains.bun = {};
      },
    },
  },
  {
    name: "a warm cache downloads nothing and keeps the cached plugins valid",
    check: (ctx) => {
      // Offline, `proto install proto <v>` fails to resolve the version
      // even when it is installed, so the script checks for it first.
      const run = runScript(ctx.script, { warm: true, moonProto: true });
      assert.equal(run.status, 0, run.output);
      assert.deepEqual(run.curl, [], "a warm cache downloaded proto");
      assert.deepEqual(run.install, ["install"]);
      // proto deletes and re-fetches a plugin older than its cache
      // duration, and the restored files keep their old mtimes.
      assert.match(run.githubEnv, /^PROTO_CACHE_DURATION=\d{9,}$/m);
      // proto loads its own plugins from moonrepo's new name, titon, on
      // ghcr.io (NOC-1068).
      assert.match(run.githubEnv, /^PROTO_BUILTIN_REGISTRY_NAMESPACE=titon$/m);
      assert.match(run.githubPath, /\/\.proto\/bin$/m);
      assert.match(run.githubPath, /\/\.proto\/shims$/m);
    },
    mutants: {
      "downloads proto even when it is installed": (ctx) =>
        editScript(ctx, '"$(installed_version)" != "$PROTO_VERSION"', "true"),
      "installs moon's proto even when it is installed": (ctx) =>
        editScript(
          ctx,
          '[[ ! -x "$PROTO_HOME/tools/proto/$PROTO_VERSION/proto" ]]',
          "true",
        ),
      "keeps proto's default plugin cache duration": (ctx) =>
        editScript(ctx, 'echo "PROTO_CACHE_DURATION=', 'echo "UNUSED='),
      "loads proto's plugins from moonrepo's old name": (ctx) =>
        editScript(
          ctx,
          'echo "PROTO_BUILTIN_REGISTRY_NAMESPACE=',
          'echo "UNUSED=',
        ),
    },
  },
  {
    name: "a cold install downloads the pinned proto from GitHub, retrying with backoff",
    check: (ctx) => {
      const version = protoVersion(ctx.script);
      const run = runScript(ctx.script, { warm: false, curlFails: 2 });
      assert.equal(run.status, 0, run.output);
      assert.equal(run.curl.length, 3, "not three download attempts");
      for (const call of run.curl) {
        assert.match(call, /--fail\b/);
        assert.ok(
          call.includes(
            `https://github.com/titon/proto/releases/download/v${version}/proto_cli-`,
          ),
          call,
        );
      }
      assert.deepEqual(run.sleep, ["10", "20"], "no growing backoff");
      assert.ok(run.installed, "proto is not in ~/.proto/bin");
      assert.deepEqual(run.install, INSTALLS(version));
    },
    mutants: {
      "tries once": (ctx) => editScript(ctx, "ATTEMPTS=3", "ATTEMPTS=1"),
      "does not install moon's proto": (ctx) =>
        editScript(ctx, 'proto install proto "$PROTO_VERSION"', "true"),
      "waits a constant time": (ctx) =>
        editScript(ctx, "$((10 * attempt))", "10"),
    },
  },
  {
    // proto_cli-<target>.tar.xz for each runner the script supports, as
    // proto's release publishes them.
    name: "the script pins the SHA-256 of each release archive",
    check: (ctx) => {
      for (const target of TARGETS) {
        assert.match(
          ctx.script,
          new RegExp(`target="${target}"; sha256="[0-9a-f]{64}"`),
          target,
        );
      }
    },
    mutants: {
      "pins no hash for macOS on arm64": (ctx) =>
        editScript(
          ctx,
          'target="aarch64-apple-darwin"; sha256=',
          'target="aarch64-apple-darwin"; unused=',
        ),
    },
  },
  {
    name: "an archive that does not match its pinned SHA-256 is never unpacked, and the job fails naming it",
    check: (ctx) => {
      const run = runScript(ctx.script, { warm: false, published: false });
      assert.notEqual(run.status, 0);
      assert.match(
        run.output,
        /^::error title=[^:]+::proto_cli-[\w-]+\.tar\.xz\b.*SHA-256/m,
      );
      assert.ok(!run.installed, "the unverified proto was installed");
      assert.deepEqual(run.install, [], "the unverified proto ran");
    },
    mutants: {
      "unpacks without checking": (ctx) =>
        editScript(ctx, '[[ "$actual" != "$sha256" ]]', "false"),
    },
  },
  {
    name: "a download that keeps failing fails the job naming the host",
    check: (ctx) => {
      const run = runScript(ctx.script, { warm: false, curlFails: 99 });
      assert.notEqual(run.status, 0);
      assert.equal(run.curl.length, 3);
      assert.match(
        run.output,
        /^::error title=[^:]+::.*\bgithub\.com\b.*after 3 attempts/m,
      );
      assert.equal(run.install.length, 0, "proto install ran without proto");
    },
    mutants: {
      "reports the bare curl error": (ctx) =>
        editScript(ctx, "from $(host_of", "from $(true"),
    },
  },
  {
    name: "a proto install that keeps failing is retried and names the host",
    check: (ctx) => {
      const retried = runScript(ctx.script, { warm: true, installFails: 2 });
      assert.equal(retried.status, 0, retried.output);
      assert.deepEqual(retried.install, [
        "install",
        "install",
        ...INSTALLS(protoVersion(ctx.script)),
      ]);
      assert.deepEqual(retried.sleep, ["10", "20"]);

      const failed = runScript(ctx.script, { warm: true, installFails: 99 });
      assert.notEqual(failed.status, 0);
      assert.deepEqual(failed.install, ["install", "install", "install"]);
      assert.match(
        failed.output,
        /^::error title=[^:]+::.*\bnodejs\.org\b.*after 3 attempts/m,
      );
    },
    mutants: {
      "runs proto install once": (ctx) =>
        editScript(ctx, 'if ! retry "$@"; then', 'if ! "$@"; then'),
      "names no host": (ctx) => editScript(ctx, '$(hosts_in "$LOG")', ""),
    },
  },
];

runWorkflowChecks({ files: load(), clone, checks });
