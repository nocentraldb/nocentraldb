// NOC-627: the event order when the 2 s cap runs out mid-composition (Chromium, real IME through the DevTools protocol).
// Logs each composition and input event with the DOM, ProseMirror and Y.Doc text at that moment.
import { open, sleep, caretAtEndOf } from "./lib.mjs";
for (const entry of ["page"]) {
const { browser, page } = await open("chromium", entry);
await page.evaluate(() => window.spike.setup(1));
await caretAtEndOf(page, 0);
await page.keyboard.type("x");
await page.evaluate(() => {
  const s = window.spike.s; const el = s.element;
  const line = () => el.querySelector("p")?.textContent.slice(-6);
  for (const t of ["compositionstart","compositionupdate","compositionend","beforeinput","input","blur"]) el.addEventListener(t, (e) => s.log.push({ at: performance.now(), what: "ev:"+t, data: `${e.data ?? ""}|${e.inputType ?? ""}|dom=${line()}|pmText=${s.held.isDestroyed?"(destroyed)":s.held.state.doc.firstChild.textContent.slice(-6)}|Y=${s.body.doc.getXmlFragment("default").get(0).toString().slice(-20)}` }), true);
  s.held.on("contentError", () => s.log.push({ at: performance.now(), what: "contentError", data: `editable=${s.held.isEditable}|dom=${line()}` }));
});
const cdp = await page.context().newCDPSession(page);
await cdp.send("Input.imeSetComposition", { text: "か", selectionStart: 1, selectionEnd: 1 });
await page.evaluate(() => window.spike.s.ben());
await sleep(2300);
await page.evaluate(() => window.spike.s.log.push({at: performance.now(), what: "--- IME sends かな"}));
await cdp.send("Input.imeSetComposition", { text: "かな", selectionStart: 2, selectionEnd: 2 });
await cdp.send("Input.insertText", { text: "かな" });
await sleep(800);
console.log(await page.evaluate(() => window.spike.s.log.filter(l => !/^on(Transaction|Update|SelectionUpdate|Focus|Create)$/.test(l.what)).slice(2).map(l => `${l.at.toFixed(0)} ${l.what} ${l.data ?? ""}`).join("\n")));
await browser.close();
}
