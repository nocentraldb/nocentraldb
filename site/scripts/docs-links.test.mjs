// The docs' links, in the built site (NOC-361): the developer docs are pages
// of the site, rendered from docs/, so a link to one stays on the site; no
// link of the site breaks, its anchor included; and a link to a file of the
// repository on GitHub names a file or folder that exists on this commit.
// The sidebar lists every rendered doc.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { currentInstallLines, withInstallLines } from "../src/install.mjs";
import { REPO_DOCS } from "../src/repo-docs.mjs";

const site = join(dirname(fileURLToPath(import.meta.url)), "..");
const repo = join(site, "..");
const dist = join(site, "dist");
const GIT = "https://github.com/nocentraldb/nocentraldb/";

/** Every built HTML page, relative to dist. */
const pages = (dir = dist) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return pages(path);
    return entry.name.endsWith(".html") ? [relative(dist, path)] : [];
  });

const html = new Map(
  pages().map((p) => [p, readFileSync(join(dist, p), "utf8")]),
);

/** The hrefs of a page's content, without its head, header and sidebar. */
const hrefs = (text) =>
  [...text.matchAll(/<a\b[^>]*\bhref="([^"]*)"/g)].map((m) =>
    m[1].replaceAll("&amp;", "&"),
  );

/** The built file a site path is served from, or undefined. */
const served = (path) =>
  [path, join(path, "index.html"), `${path}.html`].find(
    (p) =>
      html.has(p) ||
      (p !== "" && !p.endsWith("/") && existsSync(join(dist, p))),
  );

const ids = (text) =>
  new Set([...text.matchAll(/\bid="([^"]*)"/g)].map((m) => m[1]));

test("every link within the site leads to a built page, and its anchor exists", () => {
  const broken = [];
  for (const [page, text] of html) {
    for (const href of hrefs(text)) {
      if (!href.startsWith("/") && !href.startsWith("#")) continue;
      const [path, anchor] = href.startsWith("#")
        ? [`/${page}`, href.slice(1)]
        : href.split("#");
      const file = served(decodeURI(path).replace(/^\//, ""));
      if (!file) {
        broken.push(`${page}: ${href}`);
        continue;
      }
      if (
        anchor &&
        html.has(file) &&
        !ids(html.get(file)).has(decodeURIComponent(anchor))
      )
        broken.push(`${page}: ${href} (no anchor)`);
    }
  }
  assert.deepEqual(broken, []);
});

test("every link to the repository on GitHub names a file or folder of this commit", () => {
  const broken = [];
  for (const [page, text] of html)
    for (const href of hrefs(text)) {
      const m = href.match(
        /^https:\/\/github\.com\/nocentraldb\/nocentraldb\/(?:blob|tree)\/main\/([^#?]*)/,
      );
      if (m && !existsSync(join(repo, decodeURI(m[1]))))
        broken.push(`${page}: ${href}`);
    }
  assert.deepEqual(broken, []);
});

test("a link to a doc the site renders stays on the site", () => {
  const out = [];
  for (const [page, text] of html)
    for (const href of hrefs(text))
      for (const doc of REPO_DOCS)
        if (href.startsWith(`${GIT}blob/main/docs/${doc.file}`))
          out.push(`${page}: ${href}`);
  assert.deepEqual(out, []);
});

test("every rendered doc is a page with its Markdown copy", () => {
  for (const doc of REPO_DOCS) {
    assert.ok(html.has(`${doc.slug}/index.html`), doc.slug);
    assert.ok(existsSync(join(dist, `${doc.slug}.md`)), `${doc.slug}.md`);
  }
});

// texts.test.mjs checks the order of the sidebar's first entries.
test("the sidebar lists every rendered doc, the two guides first", () => {
  const text = html.get("docs/index.html");
  const nav = text.slice(text.indexOf('id="starlight__sidebar"'));
  const order = [...nav.matchAll(/<a href="(\/docs\/[^"]*)"/g)].map(
    (m) => m[1],
  );
  for (const doc of REPO_DOCS)
    assert.ok(order.includes(`/${doc.slug}/`), doc.slug);
  assert.deepEqual(
    REPO_DOCS.slice(0, 2).map((doc) => doc.file),
    ["getting-started.md", "getting-started-browser.md"],
  );
});

test("every docs page and its Markdown copy install the current npm and cargo lines", () => {
  const { npm, cargo } = currentInstallLines(new URL(`file://${repo}/`));
  const current = withInstallLines(
    [
      "cargo add nocentraldb@0.0.0",
      "cargo install ncdb --version 0.0.0",
      "cargo install ncdb-relay-server --version 0.0.0",
    ].join("\n"),
    { npm, cargo },
  ).split("\n");
  const stale = [];
  for (const [page, text] of html) {
    if (!page.startsWith("docs/")) continue;
    const copy = join(dist, `${dirname(page)}.md`);
    for (const [where, words] of [
      [page, text],
      [copy, existsSync(copy) ? readFileSync(copy, "utf8") : ""],
    ]) {
      for (const m of words.matchAll(
        /npm install @nocentraldb\/sdk(@[\w.-]+)?/g,
      ))
        if (m[0] !== npm) stale.push(`${where}: ${m[0]}`);
      // Only code blocks: a sentence may name `cargo install ncdb` as a tool.
      const blocks = where.endsWith(".md")
        ? [...words.matchAll(/```[^\n]*\n([\s\S]*?)```/g)]
        : [...words.matchAll(/<pre[^>]*>([\s\S]*?)<\/pre>/g)];
      const code = blocks
        .map((b) => b[1].replace(/<\/div>/g, "\n").replace(/<[^>]+>/g, ""))
        .join("\n");
      for (const m of code.matchAll(
        /cargo (?:add nocentraldb|install (?:ncdb-relay-server|ncdb))(?:@[\w.-]+| --version [\w.-]+| --git \S+(?: --tag \S+)?)?(?![\w.-])/g,
      ))
        if (!current.includes(m[0])) stale.push(`${where}: ${m[0]}`);
    }
  }
  assert.deepEqual(stale, []);
});
