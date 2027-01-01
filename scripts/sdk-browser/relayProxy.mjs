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
 * requests, holdPartsAfter(n), holdFilesAfter(bytes), throttleParts(rate),
 * stopPartsAfter(bytes), held(), release(), close() }. Each request records
 * when it came (`at`) and when its answer began (`answeredAt`). `url` is
 * what the relay takes as `--public-url`, `ws` what a member takes as its
 * relay, `to` names the relay's port once it listens.
 */
export const startProxy = async () => {
  let upstream;
  let partsAfter = null;
  let filesAfter = null;
  // The rate all part uploads share, in bytes per second, and when the
  // shared line is free again; and after how many body bytes each part
  // stops for good (NOC-1017).
  let partRate = null;
  let lineFreeAt = 0;
  let partsStopAfter = null;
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

  /**
   * Sends a part's body from `from` to `to` at the shared rate, one slice
   * of 4 KiB at a time: a connection reserves the line for its next slice
   * only once its last one went, so that parts sharing the line take turns
   * every slice and none waits long (the local relay ends a request that
   * sends nothing for 10 s). Stops for good after `partsStopAfter` bytes;
   * ends `to` behind the last slice.
   */
  const pumpPart = (from, to, request) => {
    const SLICE = 4096;
    const queue = [];
    let busy = false;
    let ended = false;
    request.sent = 0;
    request.longestGap = 0;
    let lastWrite = null;
    const write = (slice) => {
      if (to.destroyed) return;
      const now = Date.now();
      if (lastWrite !== null) {
        request.longestGap = Math.max(request.longestGap, now - lastWrite);
      }
      lastWrite = now;
      to.write(slice);
      request.sent += slice.length;
    };
    const next = () => {
      if (busy) return;
      const slice = queue.shift();
      if (slice === undefined) {
        if (ended) to.end();
        else if (!request.stopped) from.resume();
        return;
      }
      if (partRate === null) {
        write(slice);
        next();
        return;
      }
      busy = true;
      const now = Date.now();
      lineFreeAt = Math.max(now, lineFreeAt) + (slice.length / partRate) * 1000;
      setTimeout(() => {
        busy = false;
        write(slice);
        next();
      }, lineFreeAt - now);
    };
    from.on("data", (chunk) => {
      let piece = chunk;
      if (
        partsStopAfter !== null &&
        request.sent + queue.length * SLICE + piece.length > partsStopAfter
      ) {
        const room =
          partsStopAfter -
          request.sent -
          queue.reduce((n, q) => n + q.length, 0);
        piece = piece.subarray(0, Math.max(room, 0));
        request.stopped = true;
      }
      from.pause();
      for (let at = 0; at < piece.length; at += SLICE) {
        queue.push(piece.subarray(at, at + SLICE));
      }
      next();
    });
    from.on("end", () => {
      ended = true;
      if (!busy && queue.length === 0) to.end();
    });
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
    server.once("data", () => {
      if (request) request.answeredAt = Date.now();
    });
    const isPart = request?.kind === "parts" && request.method === "PUT";
    if (isPart && (partRate !== null || partsStopAfter !== null)) {
      pumpPart(client, server, request);
    } else {
      client.pipe(server);
    }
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
      if (request) {
        request.at = Date.now();
        requests.push(request);
      }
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
    /** Sends the bodies of every part upload from now on at `bytesPerSecond` in all, or as fast as they come with null. */
    throttleParts: (bytesPerSecond) => {
      partRate = bytesPerSecond;
      lineFreeAt = 0;
    },
    /** Stops each part upload from now on for good after `bytes` of its body, or never with null. */
    stopPartsAfter: (bytes) => {
      partsStopAfter = bytes;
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
