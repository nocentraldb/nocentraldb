// A published release of @nocentraldb/sdk, as npm serves it (NOC-1040):
// upgrade06.e2e.test.mjs runs 0.6.0-beta.4 in a page before main's build,
// on the same origin, so main's build opens what that release wrote. The
// tarball is fetched from the npm registry once, checked against the
// integrity npm published for it, and unpacked under target/sdk-browser/;
// a second run reuses it.
//
//   node scripts/sdk-browser/published.mjs   (fetches it, prints its dist)
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { ROOT } from "./build.mjs";

/** The releases the tests run, with the integrity npm lists for each tarball (`npm view @nocentraldb/sdk@<version> dist.integrity`). */
export const RELEASES = {
  "0.6.0-beta.4":
    "sha512-yWsgCSLZTV9mCmtoZWTLen3t+55NddinaGn+4aQ6KkktvcW9t/KTadjZW9J0kGe85Jxxvio+XkOb8ymha8R+Zw==",
};

const REGISTRY = "https://registry.npmjs.org/@nocentraldb/sdk/-/sdk-";

/** The dist directory of the published `version`, fetched and checked once. */
export const published = async (version) => {
  const integrity = RELEASES[version];
  if (!integrity) throw new Error(`no integrity known for ${version}`);
  const dir = join(ROOT, "target", "sdk-browser", "published", version);
  const dist = join(dir, "package", "dist");
  if (existsSync(join(dist, "index.js"))) return dist;
  const response = await fetch(`${REGISTRY}${version}.tgz`);
  if (!response.ok) {
    throw new Error(`npm answered ${response.status} for ${version}`);
  }
  const tarball = Buffer.from(await response.arrayBuffer());
  const [algorithm, expected] = integrity.split(/-(.*)/s);
  const actual = createHash(algorithm).update(tarball).digest("base64");
  if (actual !== expected) {
    throw new Error(`the tarball of ${version} does not match its integrity`);
  }
  const unpacking = `${dir}.unpacking`;
  rmSync(unpacking, { recursive: true, force: true });
  mkdirSync(unpacking, { recursive: true });
  const file = join(unpacking, "package.tgz");
  writeFileSync(file, tarball);
  const tar = spawnSync("tar", ["xzf", file, "-C", unpacking], {
    stdio: "inherit",
  });
  if (tar.status !== 0) throw new Error(`tar failed on ${version}`);
  rmSync(dir, { recursive: true, force: true });
  renameSync(unpacking, dir);
  return dist;
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const version of Object.keys(RELEASES)) {
    console.log(await published(version));
  }
}
