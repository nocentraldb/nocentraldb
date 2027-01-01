// A TCP proxy in front of the local relay for the stored-file tests
// (NOC-853): the relay names it as its `--public-url`, so every part a
// member uploads (`PUT /parts/<token>`) and every file it downloads
// (`GET /files/<token>`, with its `Range`) passes through it. The relay
// serves one request per connection (crates/ncdb-relay-server/src/http.rs),
// so the proxy reads the head of each connection, records it, and can hold
// a part or a download until the test releases it, in place of fixed
// waits. A WebSocket connection passes through as it is.
import { createConnection, createServer } from "node:net";

/** The method, the kind of URL (`parts`, `files`, ...) and the first byte of a `Range` of an HTTP head, or null when it is not one. */
const parse = (head) => {
  const text = head.toString("latin1");
  const line = text.slice(0, text.indexOf("\r\n"));
  const [method, path] = line.split(" ");
  if (!method || !path?.startsWith("/")) return null;
  const range = text.match(/\r\nrange:\s*bytes=(\d+)-/i);
  return {
    method,
    kind: path.split("/")[1],
    from: range ? Number(range[1]) : 0,
  };
};

/**
 * Starts the proxy on a free port; resolves to { url, ws, to(port),
 * requests, holdPartsAfter(n), holdFilesAfter(bytes), held(), release(),
 * close() }. `url` is what the relay takes as `--public-url`, `ws` what a
 * member takes as its relay, `to` names the relay's port once it listens.
 */
export const startProxy = async () => {
  let upstream;
  let partsAfter = null;
  let filesAfter = null;
  let parts = 0;
  const waiting = [];
  const requests = [];
  const sockets = new Set();

  const pipeFile = (from, to, limit, request) => {
    let sent = 0;
    from.on("data", (chunk) => {
      if (limit === null || filesAfter === null) {
        to.write(chunk);
        return;
      }
      const room = limit - sent;
      if (chunk.length <= room) {
        sent += chunk.length;
        to.write(chunk);
        return;
      }
      if (room > 0) to.write(chunk.subarray(0, room));
      sent = limit;
      from.pause();
      request.held = true;
      waiting.push(() => {
        request.held = false;
        to.write(chunk.subarray(Math.max(room, 0)));
        limit = null;
        from.resume();
      });
    });
    from.on("end", () => to.end());
  };

  const forward = (client, head, request) => {
    const server = createConnection({ host: "127.0.0.1", port: upstream });
    sockets.add(server);
    server.on("close", () => sockets.delete(server));
    const fail = () => {
      client.destroy();
      server.destroy();
    };
    server.on("error", fail);
    client.on("error", fail);
    client.on("close", () => server.destroy());
    server.write(head);
    client.pipe(server);
    if (request?.kind === "files" && request.method === "GET") {
      pipeFile(server, client, filesAfter, request);
    } else {
      server.pipe(client);
    }
    client.resume();
  };

  const proxy = createServer((client) => {
    sockets.add(client);
    client.on("close", () => sockets.delete(client));
    client.on("error", () => client.destroy());
    let head = Buffer.alloc(0);
    const read = (chunk) => {
      head = Buffer.concat([head, chunk]);
      if (head.indexOf("\r\n\r\n") < 0 && head.length < 65536) return;
      client.off("data", read);
      client.pause();
      const request = parse(head);
      if (request) requests.push(request);
      const isPart = request?.kind === "parts" && request.method === "PUT";
      if (isPart && partsAfter !== null && parts >= partsAfter) {
        request.held = true;
        waiting.push(() => {
          request.held = false;
          if (client.destroyed) return;
          parts += 1;
          forward(client, head, request);
        });
        return;
      }
      if (isPart) parts += 1;
      forward(client, head, request);
    };
    client.on("data", read);
  });
  await new Promise((resolve) => proxy.listen(0, "127.0.0.1", resolve));
  const { port } = proxy.address();
  return {
    url: `http://127.0.0.1:${port}`,
    ws: `ws://127.0.0.1:${port}`,
    to: (relayPort) => {
      upstream = relayPort;
    },
    requests,
    /** Holds every part uploaded after the first `n`. */
    holdPartsAfter: (n) => {
      partsAfter = n;
    },
    /** Holds each download after its first `bytes` bytes. */
    holdFilesAfter: (bytes) => {
      filesAfter = bytes;
    },
    /** How many requests the proxy holds now. */
    held: () => requests.filter((request) => request.held).length,
    /** Lets every held request go on, and holds nothing more. */
    release: () => {
      partsAfter = null;
      filesAfter = null;
      for (const go of waiting.splice(0)) go();
    },
    close: () =>
      new Promise((resolve) => {
        for (const socket of sockets) socket.destroy();
        proxy.close(() => resolve());
      }),
  };
};
