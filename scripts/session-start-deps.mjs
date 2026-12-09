// Installs the dependencies of a cloud session's checkout at session start
// (NOC-65).
//
// A cloud session's container is restored from a snapshot taken when the
// environment was built; its node_modules holds what `pnpm install` installed
// then. A dependency added to pnpm-lock.yaml on main since is missing, and
// the tests that import it fail. This script runs after session-start-git.mjs
// has put the checkout on HEAD. When pnpm-lock.yaml differs from the lockfile
// node_modules was last installed from, it runs
// `pnpm install --frozen-lockfile`. It records the lockfile's hash in
// node_modules/.session-start-deps after a successful install; no record (a
// fresh snapshot) counts as a difference. It runs only in cloud sessions
// (CLAUDE_CODE_REMOTE=true) and always exits 0: a failed install is reported
// and tried again at the next session start.
//
// Before that, it gives the session's cargo builds their settings (NOC-838):
// it writes the user's cargo config ($CARGO_HOME/config.toml, ~/.cargo by
// default) with incremental compilation and debug info off. A full
// `pnpm gates` grew `target/` to 55.8 GiB with the workspace's profile,
// close to a cloud session's disk allowance of about 70 GiB, and to 15.2 GiB
// with these settings. They change only what cargo keeps on disk, not what
// the gates build or test. The config lives only as long as the container,
// so local builds and CI keep the workspace's profile. Writing it is silent;
// a cargo config the script did not write is kept, and the script says so.
//
// It also fetches origin's main (NOC-873). The clone's origin/main can stand
// where the environment's snapshot left it, behind HEAD, and
// `repo:test-changes` and `repo:format-changes` compare the branch with
// origin/main; a stale one counts other tickets' changes against the branch.
// A checkout without an origin is left alone; a failed fetch is reported,
// with the command to run by hand.
// The hook runs this file with `node -e`, so it imports nothing local.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const NAME = "session-start-deps";
const LOCKFILE = "pnpm-lock.yaml";
const RECORD = "node_modules/.session-start-deps";
const CARGO_MARKER =
  "# Written by the session start of a cloud session (NOC-838).";
const CARGO_CONFIG = `${CARGO_MARKER}
# A full \`pnpm gates\` then fits the session's disk; see docs/repository.md.

[build]
incremental = false

[profile.dev]
debug = 0
`;

if (process.env.CLAUDE_CODE_REMOTE !== "true") process.exit(0);
writeCargoConfig();
fetchMain();
if (!existsSync(LOCKFILE)) process.exit(0);

const hash = createHash("sha256").update(readFileSync(LOCKFILE)).digest("hex");
const installed = existsSync(RECORD) ? readFileSync(RECORD, "utf8").trim() : "";
if (installed === hash) process.exit(0);

const run = spawnSync("pnpm", ["install", "--frozen-lockfile"], {
  encoding: "utf8",
});
if (run.status !== 0) {
  const output = `${run.stdout ?? ""}${run.stderr ?? ""}`.trim();
  const reason = run.error ? run.error.message : `exit code ${run.status}`;
  console.log(
    `${NAME}: \`pnpm install --frozen-lockfile\` failed (${reason}); node_modules may miss dependencies. Run \`pnpm install\` once if a test fails with a missing module.`,
  );
  if (output) console.log(output.split("\n").slice(-20).join("\n"));
  process.exit(0);
}

mkdirSync("node_modules", { recursive: true });
writeFileSync(RECORD, `${hash}\n`);
console.log(
  `${NAME}: ${LOCKFILE} differed from the lockfile node_modules was installed from; ran \`pnpm install --frozen-lockfile\`.`,
);

function writeCargoConfig() {
  const home = process.env.CARGO_HOME || join(homedir(), ".cargo");
  const path = join(home, "config.toml");
  try {
    const current = existsSync(path) ? readFileSync(path, "utf8") : null;
    if (current === CARGO_CONFIG) return;
    if (current !== null && !current.startsWith(CARGO_MARKER)) {
      console.log(
        `${NAME}: kept ${path}, which the session start did not write; a full \`pnpm gates\` may not fit the disk. Run it as \`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 pnpm gates\`.`,
      );
      return;
    }
    mkdirSync(home, { recursive: true });
    writeFileSync(path, CARGO_CONFIG);
  } catch (error) {
    console.log(`${NAME}: could not write ${path} (${error.message}).`);
  }
}

function fetchMain() {
  const origin = spawnSync("git", ["remote", "get-url", "origin"]);
  if (origin.status !== 0) return;
  const run = spawnSync("git", ["fetch", "--quiet", "origin", "main"], {
    encoding: "utf8",
    timeout: 60_000,
  });
  if (run.status === 0) return;
  const reason = run.error ? run.error.message : `exit code ${run.status}`;
  console.log(
    `${NAME}: could not fetch origin/main (${reason}); \`repo:test-changes\` may count other tickets' changes. Run \`git fetch origin main\` before \`pnpm gates\`.`,
  );
}
