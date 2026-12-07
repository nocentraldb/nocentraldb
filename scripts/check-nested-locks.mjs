// NOC-677: every Cargo workspace nested in the repository, with its own
// Cargo.lock (the Tauri test app, the first-sync benchmark), keeps that lock
// current. Such a lock names root crates by path, so a root dependency change
// can leave it stale; its own workflow then refuses it with --locked, but only
// after the change is merged. This check runs `cargo metadata --locked` on
// each tracked Cargo.lock other than the root one and fails on every lock
// cargo would have to change. The root Cargo.lock is left to the Rust tasks,
// which all build with --locked. It runs from the repository root, reads the
// file list from git, and needs the network on a cold cargo registry.
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";

const git = spawnSync("git", ["ls-files", "-z", "--", "*Cargo.lock"], {
  encoding: "utf8",
});
if (git.status !== 0) {
  process.stderr.write(`check-nested-locks: git ls-files: ${git.stderr}`);
  process.exit(2);
}
const locks = git.stdout
  .split("\0")
  .filter((file) => file !== "" && file !== "Cargo.lock")
  .sort();

let failed = 0;
for (const lock of locks) {
  const manifest = join(dirname(lock), "Cargo.toml");
  const r = spawnSync(
    "cargo",
    [
      "metadata",
      "--locked",
      "--format-version",
      "1",
      "--manifest-path",
      manifest,
    ],
    { encoding: "utf8", stdio: ["ignore", "ignore", "pipe"] },
  );
  if (r.status === 0) {
    process.stdout.write(`${lock} is current\n`);
  } else if (/--locked was passed/.test(r.stderr)) {
    failed += 1;
    process.stderr.write(
      `check-nested-locks: ${lock} is not current; run \`cargo update --workspace --manifest-path ${manifest}\` and commit it.\n`,
    );
  } else {
    failed += 1;
    process.stderr.write(
      `check-nested-locks: cargo metadata failed on ${lock}:\n${r.stderr}`,
    );
  }
}
process.exit(failed === 0 ? 0 : 1);
