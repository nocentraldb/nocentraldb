// NOC-652 spike: runs page/bench.html in the pre-installed Chromium for a
// comparison with WebKitGTK, where opfs-sahpool works. Usage:
//   node spikes/noc-652/chromium-bench.mjs 'single=500&batch=10000&blobMb=20'

import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { extname, join } from "node:path";

const { chromium } = createRequire(import.meta.url)("playwright");
const root = join(import.meta.dirname, "page");
const types = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".wasm": "application/wasm",
};
const reports = [];
let done;
const finished = new Promise((r) => {
  done = r;
});
const server = createServer(async (req, res) => {
  if (req.method === "POST") {
    let body = "";
    for await (const c of req) body += c;
    const data = JSON.parse(body || "{}");
    if (data.done) done();
    else reports.push(data);
    res.writeHead(204).end();
    return;
  }
  try {
    const path = new URL(req.url, "http://x").pathname;
    const buf = await readFile(join(root, path));
    res
      .writeHead(200, {
        "content-type": types[extname(path)] ?? "application/octet-stream",
      })
      .end(buf);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto(
  `http://127.0.0.1:${server.address().port}/bench.html?${process.argv[2] ?? ""}`,
);
await finished;
console.log(`# Chromium ${browser.version()}`);
for (const r of reports) console.log(JSON.stringify(r));
await browser.close();
server.close();
