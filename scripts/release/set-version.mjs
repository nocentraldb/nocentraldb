#!/usr/bin/env node
// Writes one full version (X.Y.Z, X.Y.Z-alpha.N or X.Y.Z-beta.N) into the
// manifests of a checkout (docs/release-management.md, "Versioning"): the
// alpha and publish jobs run it in their build checkout, the cut runs it on
// the release branch. What it writes:
//
// - Cargo.toml: the version of [workspace.package] (the crates inherit it),
//   and the pin version = "=<version>" of every [workspace.dependencies]
//   entry with a path, inserted where it is missing, so a prerelease version
//   resolves between workspace crates. An entry whose crate manifest says
//   publish = false keeps its path and gets no pin, so that cargo drops it
//   from a published crate's dev-dependencies.
// - every packages/*/package.json and apps/*/package.json: the value of its
//   top-level "version", and each pin of a workspace package in its
//   dependencies, peerDependencies and optionalDependencies, such as
//   @nocentraldb/tiptap's peer @nocentraldb/sdk (NOC-606), and no other
//   byte of the file; a workspace: range stays.
// - Cargo.lock, unless --no-lock: the version of every workspace member,
//   rewritten directly, the way cargo update --workspace writes it. It needs
//   no cargo, registry index or network, so it works in a fresh CI runner
//   without a cargo cache (NOC-281).
// - every Cargo.lock of a nested workspace under crates/ or scripts/, such
//   as the Tauri test app's or the first-sync benchmark's, unless --no-lock:
//   the version of each workspace member of the root lock that it names, the
//   same way; its own packages keep theirs (NOC-786, NOC-822).
//
// Everything is read and validated before anything is written: an invalid
// version or a manifest or lock the reader cannot parse leaves every file as
// it was, so a rewritten manifest never stays beside a stale lock.
// Exit 0 on success, 1 with a message naming the version or the file, 2 on a
// usage error.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import {
  lockMembers,
  nestedLockFiles,
  packageJsonFiles,
  pinWorkspaceDependencies,
  publishes,
  writeLockVersions,
  writePackageVersion,
  writeWorkspacePins,
  writeWorkspaceVersion,
} from "./lib/manifests.mjs";
import { parseVersion } from "./lib/semver.mjs";

const USAGE = `usage: set-version <version> [--no-lock]
Writes <version> (X.Y.Z, X.Y.Z-alpha.N or X.Y.Z-beta.N) into Cargo.toml
[workspace.package], pins every [workspace.dependencies] path entry of a
published crate to =<version>, sets "version" in every packages/*/package.json and
apps/*/package.json, and sets the version of every workspace member in
Cargo.lock (skipped with --no-lock).`;

const fail = (message) => {
  console.error(`set-version: ${message}`);
  process.exitCode = 1;
};

const usageError = () => {
  console.error(USAGE);
  process.exit(2);
};

const parseArgs = (args) => {
  const opts = { lock: true };
  for (const arg of args) {
    if (arg === "--help") {
      console.log(USAGE);
      process.exit(0);
    } else if (arg === "--no-lock") opts.lock = false;
    else if (!arg.startsWith("--") && opts.version === undefined)
      opts.version = arg;
    else usageError();
  }
  if (opts.version === undefined) usageError();
  return opts;
};

/**
 * Whether a [workspace.dependencies] entry's crate is published. A crate
 * manifest that is missing counts as published, so the entry keeps its pin;
 * check-version reports the missing file.
 */
const published = ({ path }) => {
  const file = `${path.replace(/\/$/, "")}/Cargo.toml`;
  return (
    !existsSync(file) || at(file, () => publishes(readFileSync(file, "utf8")))
  );
};

/** fn(), or throws with the file named. */
const at = (file, fn) => {
  try {
    return fn();
  } catch (error) {
    throw new Error(`${file}: ${error.message}`);
  }
};

const main = () => {
  const { version, lock } = parseArgs(process.argv.slice(2));
  try {
    parseVersion(version);
    // Read and rewrite everything in memory first; write only when all of it
    // succeeded.
    const writes = [];
    const cargo = readFileSync("Cargo.toml", "utf8");
    writes.push([
      "Cargo.toml",
      at("Cargo.toml", () =>
        pinWorkspaceDependencies(
          writeWorkspaceVersion(cargo, version),
          version,
          published,
        ),
      ),
    ]);
    const packages = packageJsonFiles(".").map((file) => [
      file,
      readFileSync(file, "utf8"),
    ]);
    const names = new Set(
      packages.map(([file, text]) => at(file, () => JSON.parse(text).name)),
    );
    for (const [file, text] of packages) {
      const written = at(file, () =>
        writeWorkspacePins(writePackageVersion(text, version), names, version),
      );
      writes.push([file, written]);
    }
    const manifests = writes.length;
    if (lock && existsSync("Cargo.lock")) {
      const text = readFileSync("Cargo.lock", "utf8");
      writes.push([
        "Cargo.lock",
        at("Cargo.lock", () => writeLockVersions(text, version)),
      ]);
      const members = at("Cargo.lock", () => lockMembers(text));
      for (const file of nestedLockFiles(".")) {
        const nested = readFileSync(file, "utf8");
        writes.push([
          file,
          at(file, () => writeLockVersions(nested, version, members)),
        ]);
      }
    }
    for (const [file, text] of writes) writeFileSync(file, text);
    console.log(`set-version: ${version} written to ${manifests} manifests`);
  } catch (error) {
    fail(error.message);
  }
};

main();
