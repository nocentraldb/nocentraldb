// The page: starts the dedicated worker that runs the app's crate, and
// gives the console and the e2e test `window.tasks(method, ...args)`, which
// runs one call there and resolves to its result.
const worker = new Worker(new URL("./worker.js", import.meta.url), {
  type: "module",
});
const waiting = new Map();
let next = 0;

worker.onmessage = ({ data: { id, value, error } }) => {
  const call = waiting.get(id);
  waiting.delete(id);
  if (error === undefined) call.resolve(value);
  else call.reject(new Error(error));
};

window.tasks = (method, ...args) =>
  new Promise((resolve, reject) => {
    const id = next++;
    waiting.set(id, { resolve, reject });
    worker.postMessage({ id, method, args });
  });

document.body.dataset.ready = "true";
