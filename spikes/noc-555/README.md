# NOC-555 spike: rebuilding the TipTap editor with onEditor

Spike code for NOC-555. It lives only on branch
`carstenkoch/noc-555-spike-oneditor-rebuild` and is never merged.

It runs the real binding (`packages/sdk/src/richText/binding.ts`, `bind`) and the
real `ncEditor` (`packages/tiptap/src/ncEditor.ts`) over a fake core
(`src/core.ts`), in Chromium, Firefox and WebKit with Playwright. Ben, a member
on a newer app version, appends a `callout` that Anna's schema lacks. The core
folds it, and the binding pulls it.

- `src/page.ts`: Anna's page. The app holds the editor that `onEditor` handed it.
- `src/ncEditorPatched.ts`: a copy of `ncEditor` with the spike's two patches
  (marked `SPIKE PATCH`). The `patched` bundle uses it.
- `src/react.tsx`: the React example, in StrictMode.
- `run.mjs [runs] [q1,q2,q3,q4]`: the questions; writes `results.json`
  (`BROWSERS=webkit OUT=x.json` narrows a run).
- `typing.mjs`: Q1c with 20 tries per browser; writes `results-typing.json`.
- `ime-control.mjs`: the synthetic IME with and without Ben's node.
- `cap-order.mjs`: the event order when the 2 s cap runs out mid-composition (NOC-627); run `node cap-order.mjs` after `node build.mjs`.
- `cap-what-ends.mjs`: which pulled change ends a composition at the cap: a new paragraph, a change in the same paragraph, or a callout (NOC-627); run `node cap-what-ends.mjs` after `node build.mjs`.

Run it:

    npm install --no-package-lock --ignore-scripts   # react 18.3.1
    playwright install firefox webkit && playwright install-deps firefox webkit
    node run.mjs 7

The IME is real in Chromium only, through the DevTools protocol
(`Input.imeSetComposition`, `Input.insertText`). Firefox and WebKit get
synthetic composition events, with the DOM change an IME makes.
