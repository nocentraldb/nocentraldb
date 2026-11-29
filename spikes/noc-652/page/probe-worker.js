// Probes OPFS in a dedicated worker the way opfs-sahpool uses it.
const out = {};
const step = async (name, fn) => {
  try {
    out[name] = { ok: true, value: await fn() };
  } catch (e) {
    out[name] = { ok: false, error: `${e?.name}: ${e?.message}` };
  }
  return out[name];
};
(async () => {
  out.getDirectoryType = typeof navigator.storage?.getDirectory;
  out.FileSystemSyncAccessHandle = typeof self.FileSystemSyncAccessHandle;
  out.createSyncAccessHandleOnProto =
    typeof self.FileSystemFileHandle?.prototype?.createSyncAccessHandle;
  out.createWritableOnProto =
    typeof self.FileSystemFileHandle?.prototype?.createWritable;
  let root, fh, ah;
  await step("getDirectory", async () => {
    root = await navigator.storage.getDirectory();
    return root.kind;
  });
  if (root) {
    await step("getFileHandle", async () => {
      fh = await root.getFileHandle("probe.bin", { create: true });
      return fh.kind;
    });
    await step("getFile", async () => (await fh.getFile()).size);
    await step("createSyncAccessHandle", async () => {
      ah = await fh.createSyncAccessHandle();
      return "opened";
    });
    if (ah) {
      await step("syncWriteRead", async () => {
        const w = ah.write(new Uint8Array([1, 2, 3, 4]), { at: 0 });
        ah.flush();
        const buf = new Uint8Array(4);
        const r = ah.read(buf, { at: 0 });
        const size = ah.getSize();
        ah.close();
        return { w, r, size, buf: Array.from(buf) };
      });
    }
    // second attempt with explicit mode (Chromium's readwrite-unsafe extension)
    await step("createSyncAccessHandleModeReadwrite", async () => {
      const h = await fh.createSyncAccessHandle({ mode: "readwrite" });
      h.close();
      return "opened";
    });
    await step("createWritable", async () => {
      const w = await fh.createWritable();
      await w.write("hello");
      await w.close();
      return (await fh.getFile()).size;
    });
    await step("estimate", async () => navigator.storage.estimate?.());
    await step("persisted", async () => navigator.storage.persisted?.());
  }
  out.indexedDB = typeof indexedDB;
  postMessage(out);
})();
