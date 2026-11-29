// Measures what an index through a reference costs a device (RFC 0018,
// "What it costs"; NOC-570), natively and in a browser: it runs
// crates/ncdb-core/examples/through_cost.rs natively in release, builds the
// same example for wasm32 in release, runs it in a dedicated worker on
// OPFS in each Playwright engine that is installed, and prints what each
// measured as JSON. A measurement, not a test: nothing here passes or
// fails on a number, and no gate runs it.
//
//   node scripts/through-cost/measure.mjs [chromium firefox webkit]
//
// It needs wasm-bindgen in target/tools (`moon run repo:wasm-runner`) and
// the browsers (`pnpm exec playwright install chromium`).
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const ENGINES = { chromium, firefox, webkit };

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const PAGE_DIR = join(dirname(fileURLToPath(import.meta.url)), "page");
const PKG_DIR = join(ROOT, "target", "through-cost", "pkg");
const BINDGEN = join(ROOT, "target", "tools", "bin", "wasm-bindgen");
const EXAMPLE = ["-p", "ncdb-core", "--example", "through_cost", "--release"];

const run = (command, args) => {
  const result = spawnSync(command, args, {
    cwd: ROOT,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed (${result.status})`);
  }
  return result.stdout;
};

const build = () => {
  if (!existsSync(BINDGEN)) {
    throw new Error(`${BINDGEN} is missing: run \`moon run repo:wasm-runner\``);
  }
  run("cargo", [
    "build",
    "--locked",
    ...EXAMPLE,
    "--target",
    "wasm32-unknown-unknown",
  ]);
  const wasm = join(
    ROOT,
    "target",
    "wasm32-unknown-unknown",
    "release",
    "examples",
    "through_cost.wasm",
  );
  run(BINDGEN, ["--target", "web", "--out-dir", PKG_DIR, wasm]);
};

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
};

/** Serves the page and the harness on localhost, a secure context. */
const serve = () =>
  new Promise((done) => {
    const server = createServer(async (request, response) => {
      const path = decodeURIComponent(
        new URL(request.url, "http://localhost").pathname,
      );
      const [dir, rest] = path.startsWith("/pkg/")
        ? [PKG_DIR, path.slice(5)]
        : [PAGE_DIR, path.slice(1) || "index.html"];
      const file = join(dir, rest);
      const type = TYPES[extname(file)];
      if (!type || !file.startsWith(dir + sep)) {
        response.writeHead(404).end();
        return;
      }
      try {
        const body = await readFile(file);
        response.writeHead(200, {
          "content-type": type,
          "cache-control": "no-store",
        });
        response.end(body);
      } catch {
        response.writeHead(404).end();
      }
    });
    server.listen(0, "127.0.0.1", () =>
      done({
        url: `http://localhost:${server.address().port}`,
        close: () => new Promise((closed) => server.close(() => closed())),
      }),
    );
  });

/** What the harness measures in `engine`, on a fresh profile. */
const inBrowser = async (engine, url) => {
  const dir = await mkdtemp(join(tmpdir(), "ncdb-through-cost-"));
  const context = await ENGINES[engine].launchPersistentContext(dir);
  try {
    const page = context.pages()[0] ?? (await context.newPage());
    await page.goto(`${url}/`);
    await page.waitForFunction(() => window.ready === true);
    return await page.evaluate(() => window.measure());
  } finally {
    await context.close();
    await rm(dir, { recursive: true, force: true });
  }
};

const engines = process.argv.slice(2);
const results = {
  native: JSON.parse(run("cargo", ["run", "--locked", "-q", ...EXAMPLE])),
};
build();
const server = await serve();
try {
  for (const engine of engines.length > 0 ? engines : ["chromium"]) {
    try {
      results[engine] = await inBrowser(engine, server.url);
    } catch (error) {
      results[engine] = { error: String(error?.message ?? error) };
    }
  }
} finally {
  await server.close();
}
console.log(JSON.stringify(results, null, 2));
