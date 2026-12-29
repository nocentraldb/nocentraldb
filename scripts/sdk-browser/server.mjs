// Serves the page of the SDK's browser test (page/) and the package's build
// output (packages/sdk/dist/, under /sdk/) on localhost, which browsers
// treat as a secure context, so OPFS is available.
//
//   node scripts/sdk-browser/server.mjs [--port 8335]
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { dirname, extname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { DIST } from "./build.mjs";

const PAGE_DIR = join(dirname(fileURLToPath(import.meta.url)), "page");

/** What the server serves: the package's build output from `dist`, and the page. */
const roots = (dist) => [
  { prefix: "/sdk/", dir: dist },
  { prefix: "/", dir: PAGE_DIR },
];

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
};

/** The file a URL path names, or null when it lies outside every root. */
const resolve = (pathname, served) => {
  let decoded;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    return null;
  }
  if (decoded.includes("\0")) return null;
  for (const { prefix, dir } of served) {
    if (!decoded.startsWith(prefix)) continue;
    const file = join(dir, decoded.slice(prefix.length) || "index.html");
    return file.startsWith(dir + sep) ? file : null;
  }
  return null;
};

const handle = async (request, response, served) => {
  const file = resolve(
    new URL(request.url, "http://localhost").pathname,
    served,
  );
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

/**
 * Starts the server; resolves to { url, close }. Port 0 picks a free one.
 * `dist` serves another copy of the package under /sdk/, as
 * scripts/memory-budget/browser.test.mjs serves an instrumented one.
 * Only `keepAlive` keeps the process running while the server listens.
 */
export const startServer = ({
  port = 8335,
  host = "127.0.0.1",
  dist = DIST,
  keepAlive = false,
} = {}) =>
  new Promise((done, reject) => {
    const served = roots(dist);
    const server = createServer((request, response) => {
      handle(request, response, served).catch(() => {
        if (!response.headersSent) response.writeHead(500);
        response.end();
      });
    });
    server.on("error", reject);
    server.listen(port, host, () => {
      // A server a test never closes, as when it fails first, does not keep
      // the test process alive (NOC-1056); the command keeps it.
      if (!keepAlive) server.unref();
      done({
        url: `http://localhost:${server.address().port}`,
        close: () =>
          new Promise((closed) => {
            server.closeAllConnections();
            server.close(() => closed());
          }),
      });
    });
  });

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: { port: { type: "string", default: "8335" } },
  });
  const { url } = await startServer({
    port: Number(values.port),
    keepAlive: true,
  });
  console.log(`SDK browser page: ${url}/`);
}
