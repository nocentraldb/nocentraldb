// Opens the spike page in a browser.
import { chromium, firefox, webkit } from "playwright";
import { resolve } from "node:path";
export const browsers = { chromium, firefox, webkit };
const dist = resolve(import.meta.dirname, "dist");
export const open = async (name, entry = "page") => {
  const browser = await browsers[name].launch();
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.setContent(`<!doctype html><meta charset="utf-8"><body></body>`);
  await page.addScriptTag({ path: `${dist}/${entry}.js` });
  return { browser, page, errors };
};
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Puts the caret at the end of the paragraph with index `i`. */
export const caretAtEndOf = (page, i) =>
  page.evaluate((i) => {
    const p = document.querySelectorAll("#editor .ProseMirror > p")[i];
    const t = p.lastChild;
    const sel = document.getSelection();
    p.closest(".ProseMirror").focus();
    sel.collapse(t, t.length);
  }, i);
