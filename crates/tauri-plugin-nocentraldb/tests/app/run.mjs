#!/usr/bin/env node
// Builds and runs the test app (RFC 0020, "Testing on Linux, macOS and
// Windows", layers 2 and 3): the SDK's TypeScript build, the page bundled
// with esbuild, the app with cargo, and then the app itself, whose page
// reports each step on stdout as `E2E <phase>: ok|FAIL <step>`.
//
//   node crates/tauri-plugin-nocentraldb/tests/app/run.mjs [--no-keystore]
//
// On Linux the app runs under Xvfb, in a D-Bus session with GNOME Keyring
// as its Secret Service (packages: xvfb, dbus, gnome-keyring); with
// --no-keystore, without a session bus, where open must fail with
// keyStoreUnavailable and a text that names the Secret Service. On macOS and Windows it runs against the login
// keychain and the Credential Manager.
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const APP = dirname(fileURLToPath(import.meta.url));
const ROOT = join(APP, "..", "..", "..", "..");
const SDK = join(ROOT, "packages", "sdk");
const noKeystore = process.argv.includes("--no-keystore");

const run = (command, args) => {
  const result = spawnSync(command, args, { cwd: ROOT, stdio: "inherit" });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed (${result.status})`);
  }
};

// The SDK's TypeScript, with the package's version in dist/tauri/.
run(process.execPath, [join(SDK, "build.mjs"), "--ts-only"]);

// The page, bundled.
const DIST = join(APP, "page", "dist");
rmSync(DIST, { recursive: true, force: true });
mkdirSync(DIST, { recursive: true });
await build({
  entryPoints: [join(APP, "page", "page.ts")],
  bundle: true,
  format: "esm",
  target: "es2022",
  outfile: join(DIST, "page.js"),
  alias: {
    "@nocentraldb/sdk/tauri": join(SDK, "dist", "tauri", "index.js"),
    "@nocentraldb/sdk": join(SDK, "dist", "index.js"),
  },
  nodePaths: [join(SDK, "node_modules")],
  // The test model imports the SDK's sources; the page takes one SDK, the
  // package's build, so that a query of the model is one of the database.
  plugins: [
    {
      name: "one-sdk",
      setup(build) {
        build.onResolve({ filter: /packages\/sdk\/src\/index\.ts$/ }, () => ({
          path: join(SDK, "dist", "index.js"),
        }));
      },
    },
  ],
  logLevel: "warning",
});
copyFileSync(join(APP, "page", "index.html"), join(DIST, "index.html"));

// The app.
run("cargo", ["build", "--locked", "--manifest-path", join(APP, "Cargo.toml")]);
const binary = join(
  APP,
  "target",
  "debug",
  process.platform === "win32"
    ? "ncdb-tauri-test-app.exe"
    : "ncdb-tauri-test-app",
);

const dir = mkdtempSync(join(tmpdir(), "ncdb-tauri-e2e-"));
const env = { ...process.env, NCDB_E2E_DIR: join(dir, "data") };
let command = binary;
let args = [];
if (process.platform === "linux") {
  // A Secret Service for the run: GNOME Keyring in a D-Bus session of its
  // own, with an unlocked login keyring in a home of its own, written in
  // the keyring's plain-text form so that no password prompt is needed.
  const home = join(dir, "home");
  const keyrings = join(home, ".local", "share", "keyrings");
  mkdirSync(keyrings, { recursive: true });
  writeFileSync(
    join(keyrings, "login.keyring"),
    "[keyring]\ndisplay-name=login\nctime=0\nmtime=0\nlock-on-idle=false\nlock-after=false\n",
  );
  writeFileSync(join(keyrings, "default"), "login");
  env.HOME = home;
  env.XDG_DATA_HOME = join(home, ".local", "share");
  if (noKeystore) {
    // No session bus at all, so no Secret Service can be reached or
    // started on demand.
    env.DBUS_SESSION_BUS_ADDRESS = `unix:path=${join(dir, "no-bus")}`;
    command = "xvfb-run";
    args = ["-a", binary];
  } else {
    command = "dbus-run-session";
    args = [
      "--",
      "sh",
      "-c",
      'gnome-keyring-daemon --start --components=secrets >/dev/null; exec xvfb-run -a "$0"',
      binary,
    ];
  }
}
const result = spawnSync(command, args, {
  env,
  encoding: "utf8",
  timeout: 180_000,
});
rmSync(dir, { recursive: true, force: true });
const out = result.stdout ?? "";
process.stdout.write(out);
process.stderr.write(result.stderr ?? "");
const lines = out.split("\n").filter((line) => line.startsWith("E2E "));

if (noKeystore) {
  const refused = lines.some(
    (line) =>
      line.includes("keyStoreUnavailable") && line.includes("Secret Service"),
  );
  if (!refused) {
    console.error(
      "run: without a Secret Service, open did not fail with keyStoreUnavailable",
    );
    process.exit(1);
  }
  console.log(
    "run: without a Secret Service, open failed with keyStoreUnavailable",
  );
  process.exit(0);
}
if (!lines.some((line) => line.includes("sent on pagehide reached Rust"))) {
  console.log(
    "E2E main: measured: no IPC request sent on pagehide reached Rust",
  );
}
const failed = lines.filter((line) => line.includes(": FAIL"));
if (
  result.status !== 0 ||
  failed.length > 0 ||
  !lines.includes("E2E finished ok")
) {
  console.error(
    `run: the app ended with ${result.status ?? result.signal}; failed: ${failed.join("; ") || "none reported"}`,
  );
  process.exit(1);
}
console.log(
  `run: ${lines.filter((line) => line.includes(": ok")).length} steps passed`,
);
