// Bundles the spike's pages with the repository's esbuild: `page` with the
// current ncEditor, `patched` with the spike's patched copy, and `react`.
import { createRequire } from "node:module";
import { resolve } from "node:path";
const root = resolve(import.meta.dirname, "../..");
const require = createRequire(`${root}/node_modules/.pnpm/esbuild@0.25.12/node_modules/esbuild/`);
const esbuild = require("esbuild");
const one = (entryPoints, ncEditor) =>
  esbuild.build({
    entryPoints,
    absWorkingDir: import.meta.dirname,
    bundle: true,
    format: "iife",
    outdir: "dist",
    sourcemap: "inline",
    jsx: "automatic",
    define: { "process.env.NODE_ENV": '"development"' },
    alias: {
      "@nocentraldb/sdk": `${root}/packages/sdk/src/index.ts`,
      "spike:ncEditor": ncEditor,
    },
    nodePaths: [`${root}/packages/tiptap/node_modules`, `${import.meta.dirname}/node_modules`],
    logLevel: "error",
  });
export const build = () =>
  Promise.all([
    one({ page: "src/page.ts", react: "src/react.tsx" }, `${root}/packages/tiptap/src/ncEditor.ts`),
    one({ patched: "src/page.ts" }, `${import.meta.dirname}/src/ncEditorPatched.ts`),
  ]);
if (import.meta.main) await build();
