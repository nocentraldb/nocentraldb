// At the 2 s cap: does a remote change the editor CAN show also end the composition? Where Ben edits: another paragraph, or the paragraph Anna composes in.
import { open, sleep, caretAtEndOf } from "./lib.mjs";
for (const name of ["chromium"]) for (const where of ["otherParagraph", "sameParagraph", "callout"]) {
  const { browser, page } = await open(name);
  await page.evaluate(() => window.spike.setup(1));
  await caretAtEndOf(page, 0);
  await page.keyboard.type("x");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "か", selectionStart: 1, selectionEnd: 1 });
  await page.evaluate((where) => {
    const s = window.spike.s, Y = window.spike.Y;
    if (where === "callout") { s.ben(); return; }
    const ben = new Y.Doc(); ben.clientID = 2002; Y.applyUpdate(ben, Y.encodeStateAsUpdate(s.core));
    const sv = Y.encodeStateVector(s.core); const root = ben.getXmlFragment("default");
    if (where === "otherParagraph") { const p = new Y.XmlElement("paragraph"); p.insert(0, [new Y.XmlText("Ben")]); root.insert(root.length, [p]); }
    else root.get(0).get(0).insert(0, "BEN ");
    Y.applyUpdate(s.core, Y.encodeStateAsUpdate(ben, sv));
    s.log.push({ at: performance.now(), what: "benArrives" }); void s.body.folded();
  }, where);
  await sleep(2400);
  const mid = await page.evaluate(() => window.spike.s.log.filter(l => /composition|contentError|blur|pull/.test(l.what)).map(l => l.what).join(","));
  await cdp.send("Input.imeSetComposition", { text: "かな", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "かな" });
  await sleep(300);
  const t = await page.evaluate(() => window.spike.s.plain().split("\n")[0]);
  console.log(name, where, "| events:", mid, "| result:", t.slice(0, 4), "…", t.slice(-6));
  await browser.close();
}
