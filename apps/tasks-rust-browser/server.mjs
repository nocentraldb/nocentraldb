// Serves the example on localhost, a secure context: what build.mjs wrote
// into target/tasks-rust-browser/, the page, its worker, the glue and the
// module.
//
//   node apps/tasks-rust-browser/server.mjs [--port 8337]
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { OUT } from "./build.mjs";

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
};

/** The file a URL path names, or null when it names none the app serves. */
const resolve = (pathname) => {
  let decoded;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    return null;
  }
  if (decoded.includes("\0")) return null;
  const file = join(OUT, decoded === "/" ? "index.html" : decoded.slice(1));
  return file.startsWith(OUT + sep) ? file : null;
};

const handle = async (request, response) => {
  const file = resolve(new URL(request.url, "http://localhost").pathname);
  const type = file && TYPES[extname(file)];
  if (!type) {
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
};

/** Starts the server on `port` (0: any free port); resolves to its URL. */
export const startServer = ({ port = 8337 } = {}) =>
  new Promise((resolvePromise, reject) => {
    const server = createServer((request, response) => {
      handle(request, response).catch(() => response.destroy());
    });
    server.on("error", reject);
    server.listen(port, "127.0.0.1", () => {
      const url = `http://127.0.0.1:${server.address().port}`;
      resolvePromise({
        url,
        close: () => new Promise((done) => server.close(done)),
      });
    });
  });

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: { port: { type: "string", default: "8337" } },
  });
  const { url } = await startServer({ port: Number(values.port) });
  console.log(`the example runs at ${url}`);
}
