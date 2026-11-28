// The synthetic IME without and with Ben, the commit's DOM change in the same task as compositionend or not.
import { build } from "./build.mjs";
import { open, sleep, caretAtEndOf } from "./lib.mjs";
await build();
for (const name of ["chromium", "firefox", "webkit"]) for (const withBen of [false, true]) for (const sameTask of [true, false]) {
  const { browser, page } = await open(name);
  await page.evaluate(() => window.spike.setup(1));
  await caretAtEndOf(page, 0);
  await page.keyboard.type("x");
  await page.evaluate(() => { window.spike.ime.start(); window.spike.ime.update("か"); });
  await sleep(50);
  if (withBen) await page.evaluate(() => window.spike.s.ben());
  await sleep(300);
  if (sameTask) await page.evaluate(() => { window.spike.ime.update("かな"); window.spike.ime.end("かな"); });
  else { await page.evaluate(() => window.spike.ime.update("かな")); await sleep(50); await page.evaluate(() => window.spike.ime.end("かな")); }
  await sleep(300);
  await page.keyboard.type("y");
  await sleep(2600);
  const r = await page.evaluate(() => ({ t: window.spike.s.plain().split("\n")[0].slice(-5), core: window.spike.s.coreText().includes("xかなy"), e: window.spike.s.editors.length }));
  console.log(name, withBen ? "ben" : "noben", sameTask ? "commit+end in one task" : "commit, then end", JSON.stringify(r));
  await browser.close();
}
