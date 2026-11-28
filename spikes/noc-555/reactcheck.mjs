import { open, sleep } from "./lib.mjs";
for (const name of ["chromium", "firefox", "webkit"]) {
  const { browser, page, errors } = await open(name, "react");
  await page.waitForFunction(() => window.spike.editors.length > 0);
  await page.click("#editor .ProseMirror");
  await page.keyboard.press("End");
  await page.keyboard.type("r");
  await page.evaluate(() => window.spike.ben());
  await page.waitForFunction(() => window.spike.editors.length >= 3);
  await sleep(50);
  await page.keyboard.type("s");
  await page.click("#bold");
  await page.keyboard.type("t");
  await sleep(2400);
  console.log(name, await page.evaluate(() => ({ rst: window.spike.annaText().includes("rs</paragraph>") || window.spike.annaText().includes("rs"), html: window.spike.editors.at(-1).getHTML().match(/.{0,12}rs.{0,30}/)?.[0], core: window.spike.coreText().includes("<bold>t</bold>") })), errors);
  await browser.close();
}
