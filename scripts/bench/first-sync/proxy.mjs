// A TCP proxy between a fresh device and the relay that times the first
// sync's two halves. The SDK pulls a page, waits for its answer, folds it,
// then pulls the next (crates/nocentraldb/src/sync/session.rs, `pull`), so
// the time from a request the device sends to the last byte the relay
// answers before the device's next request is time spent on the relay and
// the network (the download), and the rest is time the device spends on
// its own (verifying, decrypting and folding). Pings and acknowledgements
// fall into the same split, so it is an estimate, not an exact one.
import { createConnection, createServer } from "node:net";

export const startProxy = async (target) => {
  const { hostname, port } = new URL(target);
  const clock = () => Number(process.hrtime.bigint()) / 1e6;
  const state = {
    started: null,
    lastUp: null,
    lastDown: null,
    relayMs: 0,
    up: 0,
    down: 0,
    requests: 0,
  };
  /** Closes the interval of one request: from its send to the answer's last byte. */
  const close = () => {
    if (
      state.lastUp !== null &&
      state.lastDown !== null &&
      state.lastDown > state.lastUp
    ) {
      state.relayMs += state.lastDown - state.lastUp;
    }
  };
  const server = createServer((device) => {
    const relay = createConnection({ host: hostname, port: Number(port) });
    device.on("data", (chunk) => {
      if (state.started !== null) {
        // Bytes after an answer start a new request and end the one
        // before; bytes before any answer continue the same request.
        if (state.lastUp === null || state.lastDown !== null) {
          close();
          state.lastUp = clock();
          state.lastDown = null;
          state.requests += 1;
        }
        state.up += chunk.length;
      }
      relay.write(chunk);
    });
    relay.on("data", (chunk) => {
      if (state.started !== null) {
        state.lastDown = clock();
        state.down += chunk.length;
      }
      device.write(chunk);
    });
    const end = () => {
      device.destroy();
      relay.destroy();
    };
    device.on("error", end).on("close", end);
    relay.on("error", end).on("close", end);
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `ws://127.0.0.1:${server.address().port}`,
    /** Starts timing, as the device starts its first sync. */
    start: () => {
      Object.assign(state, {
        started: clock(),
        lastUp: null,
        lastDown: null,
        relayMs: 0,
        up: 0,
        down: 0,
        requests: 0,
      });
    },
    /** What it timed until now, the device's sync taking `totalMs`. */
    split: (totalMs) => {
      close();
      const downloadMs = Math.min(state.relayMs, totalMs);
      return {
        downloadSeconds: downloadMs / 1000,
        foldSeconds: (totalMs - downloadMs) / 1000,
        bytesDown: state.down,
        bytesUp: state.up,
        requests: state.requests,
      };
    },
    close: () => new Promise((done) => server.close(done)),
  };
};
