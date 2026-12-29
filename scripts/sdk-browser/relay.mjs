// Starts the local relay server the TypeScript SDK's sync tests reach
// (NOC-176 slice 4), on a free port, with its database in a fresh
// directory. build.mjs builds it.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { RELAY } from "./build.mjs";

/** The relays still running, which end with the process that started them. */
const running = new Set();
process.on("exit", () => {
  for (const relay of running) relay.kill();
});

/**
 * Starts `binary` with `args` as a relay; resolves to { url, pid, stop }
 * once it prints the URL it listens on. A relay a test never stops, as
 * when it fails first, neither keeps the test process alive nor outlives
 * it (NOC-1056).
 */
export const startRelayWith = async (binary, args, cleanUp = () => {}) => {
  const relay = spawn(binary, args, { stdio: ["ignore", "pipe", "inherit"] });
  running.add(relay);
  const url = await new Promise((resolve, reject) => {
    let out = "";
    relay.stdout.on("data", (chunk) => {
      out += chunk;
      const found = out.match(/ws:\/\/[^\s]+/);
      if (found) resolve(found[0]);
    });
    relay.on("exit", (code) =>
      reject(new Error(`ncdb-relay ended (${code}): ${out}`)),
    );
  });
  relay.unref();
  relay.stdout.unref();
  return {
    url,
    pid: relay.pid,
    stop: () => {
      relay.kill();
      running.delete(relay);
      cleanUp();
    },
  };
};

/** Starts the relay; resolves to { url, pid, stop } once it listens. `allow` lists `--allow-*` arguments. */
export const startRelay = async (allow = []) => {
  const dir = mkdtempSync(join(tmpdir(), "sdk-browser-relay-"));
  return startRelayWith(
    RELAY,
    [
      "--database",
      join(dir, "relay.sqlite"),
      "--listen",
      "127.0.0.1:0",
      ...allow,
    ],
    () => rmSync(dir, { recursive: true, force: true }),
  );
};
