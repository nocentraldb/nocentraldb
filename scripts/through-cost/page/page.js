// The page of the through-index measurement (NOC-570): it starts the
// harness in a dedicated worker, where the view lives on OPFS, and hands
// Playwright what the worker measured.
window.measure = () =>
  new Promise((resolve, reject) => {
    const worker = new Worker("worker.js", { type: "module" });
    worker.onmessage = ({ data }) => {
      worker.terminate();
      if ("error" in data) reject(new Error(data.error));
      else resolve(data.ok);
    };
    worker.postMessage("measure");
  });
window.ready = true;
