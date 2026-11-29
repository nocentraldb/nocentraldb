import init, { run } from "./pkg/noc652_bench.js";

self.onmessage = async ({ data }) => {
  try {
    await init();
    const out = JSON.parse(
      await run(data.vfs, data.phase, data.single, data.batch, data.blobMb),
    );
    // let relaxed-idb's commit loop flush before the page ends this worker
    await new Promise((r) =>
      setTimeout(r, data.phase === "write" ? data.flushMs : 0),
    );
    postMessage(out);
  } catch (e) {
    postMessage({ vfs: data.vfs, phase: data.phase, error: String(e) });
  }
};
