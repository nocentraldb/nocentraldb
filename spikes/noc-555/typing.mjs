// Q1c with more tries: Anna keeps typing (a key every 4 ms) while Ben's node arrives on a 100 KB document.
import { writeFileSync } from "node:fs";
import { build } from "./build.mjs";
import { caretAtEndOf, open, sleep } from "./lib.mjs";
await build();
const typed = "abcdefghijklmnopqrstuvwxyz0123456789";
const out = {};
for (const name of ["chromium", "firefox", "webkit"]) for (const entry of ["page", "patched"]) {
  let lost = 0; const missing = [];
  for (let i = 0; i < 20; i++) {
    const { browser, page } = await open(name, entry);
    await page.evaluate(() => window.spike.setup(100));
    await caretAtEndOf(page, 0);
    await page.evaluate((d) => setTimeout(() => window.spike.s.ben(), d), 40 + (i % 10) * 7);
    await page.keyboard.type(typed, { delay: 4 });
    await sleep(2400);
    const r = await page.evaluate(() => ({ line: window.spike.s.plain().split("\n")[0], eq: window.spike.s.annaText() === window.spike.s.coreText(), e: window.spike.s.editors.length }));
    const got = r.line.slice(r.line.indexOf("x".repeat(20)) + 20);
    if (got !== typed || !r.eq || r.e !== 2) { lost++; missing.push([...typed].filter((c) => !got.includes(c)).join("")); }
    await browser.close();
  }
  out[`${name}/${entry}`] = { tries: 20, lostAKey: lost, missing };
  console.log(name, entry, JSON.stringify(out[`${name}/${entry}`]));
}
writeFileSync("results-typing.json", JSON.stringify(out, null, 2));
