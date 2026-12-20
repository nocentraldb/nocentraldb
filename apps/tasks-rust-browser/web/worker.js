// The dedicated worker: loads the module wasm-bindgen built from the app's
// crate, opens one device, and answers the page's calls. A pairing request
// stays here, since the page holds no Rust object.
import init, { Device } from "./pkg/tasks_rust_browser.js";

const ready = init();
let device;
let request;

const calls = {
  open: async (relay, pairing) => {
    device = await Device.open(relay ?? undefined, pairing);
  },
  // wasm-bindgen gives `None` as undefined; the page reads null.
  identity: () => device.identity() ?? null,
  requestPairing: async (identity) => {
    request = await device.requestPairing(identity);
  },
  pairingChallenged: () => request.challenged(),
  pairingCompleted: () => request.completed(),
  challengePairing: () => device.challengePairing(),
  acceptPairing: (words) => device.acceptPairing(words),
  // Drops the device, which closes its database.
  close: () => {
    device?.free();
    device = undefined;
  },
  deleteDatabase: (discard) => Device.deleteDatabase(discard),
};

self.onmessage = async ({ data: { id, method, args } }) => {
  try {
    await ready;
    const call = calls[method] ?? ((...rest) => device[method](...rest));
    postMessage({ id, value: await call(...args) });
  } catch (error) {
    postMessage({ id, error: String(error?.message ?? error) });
  }
};
