// Checks the built site's texts against what the current release ships
// (NOC-360) and against the glossary in docs/glossary.md: no page calls a
// shipped part "designed" or "not built", every page uses the glossary's
// terms, and the docs name what is not built yet on a page of its own.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const dist = join(dirname(fileURLToPath(import.meta.url)), "..", "dist");

/**
 * The visible text of a built page: tags, scripts and styles removed, and
 * with `prose` also its code, whose names follow the API, not the glossary.
 */
const text = (path, { prose = false } = {}) =>
  readFileSync(join(dist, path), "utf8")
    .replace(/<(script|style)[^>]*>[\s\S]*?<\/\1>/g, " ")
    .replace(prose ? /<(pre|code)\b[^>]*>[\s\S]*?<\/\1>/g : /(?!)/g, " ")
    .replace(/<[^>]*>/g, " ")
    .replace(/&#39;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ");

/** Every built docs page, relative to dist. */
const docsPages = (dir = "docs") =>
  readdirSync(join(dist, dir), { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return docsPages(path);
    return entry.name === "index.html" ? [path] : [];
  });

test("no docs page says that 0.2's parts are only designed", () => {
  for (const page of docsPages()) {
    const words = text(page);
    for (const stale of [
      "does not exist yet",
      "Not yet a product",
      "designed, not built",
      "once the SDK exists",
      "None of it is released yet",
      "is designed to",
      "are designed to",
      // NOC-361: the rendered docs say what 0.1 ships.
      "is not released yet",
      "Until the SDK is published to npm",
      "the interface is not built yet",
      "We have started building the core",
      "We will publish measurements when the core runs",
    ])
      assert.ok(!words.includes(stale), `${page}: "${stale}"`);
  }
});

// The start page goes straight from what NoCentralDB is for to a first
// database, and the limits moved to their own page (the owner, 2026-12-12,
// NOC-917).
test("getting started links the guides, and the limits are on their own page", () => {
  const words = text("docs/not-built-yet/index.html");
  for (const fact of ["Node.js", "storageUnavailable", "waitingForTab"])
    assert.ok(words.includes(fact), fact);
  const html = readFileSync(join(dist, "docs/index.html"), "utf8");
  for (const guide of [
    "/docs/guides/rust/",
    "/docs/guides/browser/",
    "/docs/guides/tauri/",
  ])
    assert.ok(html.includes(`href="${guide}"`), guide);
});

// The docs no longer invite comments on the RFCs (the owner, 2026-12-12,
// NOC-917): the RFC page is gone, and its old address leads to the RFC
// index in the repository.
test("the docs have no RFC page, and its old address leads to the RFC index", () => {
  const page = readFileSync(join(dist, "docs/rfcs/index.html"), "utf8");
  assert.ok(
    page.includes(
      "https://github.com/nocentraldb/nocentraldb/blob/main/docs/rfc/README.md",
    ),
    "a redirect to the RFC index",
  );
  assert.doesNotMatch(page, /feedback/i);
});

test("the relay page names the two relays 0.2 ships", () => {
  const words = text("docs/concepts/relay/index.html");
  for (const fact of ["ncdb-relay", "SQLite", "AWS", "DynamoDB"])
    assert.ok(words.includes(fact), fact);
});

test("the docs use the glossary's terms", () => {
  const found = [];
  // The glossary itself names the words to avoid.
  for (const page of docsPages().filter(
    (p) => !p.startsWith("docs/glossary/"),
  )) {
    const words = text(page, { prose: true });
    for (const avoid of [
      /\breplicas?\b/i,
      /\bsync server\b/i,
      /\bsubagents?\b/i,
      /\bmutations?\b/i,
      /\boffline mode\b/i,
    ])
      if (avoid.test(words)) found.push(`${page}: ${avoid}`);
  }
  assert.deepEqual(found, []);
});

test("the limits page says what work orders are, that none runs yet, and that erasure has its own path", () => {
  const words = text("docs/not-built-yet/index.html");
  assert.match(
    words,
    /Work orders\. Clean-up and maintenance jobs that one member does and another member checks/,
  );
  assert.match(
    words,
    /compaction, which moves old history into a signed, encrypted archive/,
  );
  assert.match(words, /None of them runs yet/);
  assert.match(
    words,
    /Erasing a person, which also needs a second account['’]s sign-off, works through its own path, in both SDKs/,
  );
  const html = readFileSync(
    join(dist, "docs/not-built-yet/index.html"),
    "utf8",
  );
  assert.ok(
    html.includes('href="/docs/concepts/erasure/"'),
    "a link to the erasure page",
  );
});

test("How NoCentralDB works explains the core concepts on one page, with the RFC diagrams", () => {
  const html = readFileSync(join(dist, "docs/how-it-works/index.html"), "utf8");
  assert.match(html, /<h1[^>]*>How NoCentralDB works<\/h1>/);
  const words = text("docs/how-it-works/index.html");
  for (const concept of [
    "space",
    "member",
    "change",
    "relay",
    "view",
    "model.lock.json",
    "member key",
    "recovery code",
  ])
    assert.ok(words.includes(concept), concept);
  for (const page of [
    "/docs/concepts/spaces/",
    "/docs/concepts/relay/",
    "/docs/concepts/convergence/",
    "/docs/concepts/erasure/",
  ])
    assert.ok(html.includes(`href="${page}"`), page);
  const images = [
    ...html.matchAll(/<img[^>]*src="\/diagrams\/([^"]+)"[^>]*>/g),
  ];
  assert.ok(images.length >= 3, "the diagrams");
  for (const [img] of images) {
    const alt = img.match(/alt="([^"]*)"/)?.[1] ?? "";
    assert.ok(alt.length > 80, `an alt text that tells what it shows: ${img}`);
  }
});

test("the sidebar lists the details in the owner's order after Getting started", () => {
  const html = readFileSync(join(dist, "docs/index.html"), "utf8");
  const sidebar = html.slice(html.indexOf('class="sidebar-content'));
  const links = [
    ...sidebar.matchAll(
      /<a href="(\/docs\/[^"]*)"[^>]*>\s*<span[^>]*>([^<]*)</g,
    ),
  ].map((m) => m[2].trim());
  // The owner's order of 2026-12-12 (NOC-917): a larger schema in the
  // overview, inviting devices, agents and people, setting up a relay, how a
  // change flows; then the guides, and what is not built yet among the rest.
  assert.deepEqual(links.slice(0, 11), [
    "Getting started",
    "Overview",
    "Spaces and members",
    "Spaces and invitations",
    "The relay",
    "Set up a relay",
    "Copies and convergence",
    "Erasing a person",
    "Getting started in Rust",
    "Getting started in the browser",
    "Getting started in a Tauri app",
  ]);
  assert.ok(links.includes("Not built yet"), "a page of what is not built yet");
  assert.ok(!links.includes("RFCs"), "no RFC page in the sidebar");
});

test("How NoCentralDB works runs one example, projects, tasks and people, through the decisions", () => {
  const words = text("docs/how-it-works/index.html");
  for (const decision of [
    "people",
    "projects",
    "tasks",
    "nc.link",
    "nc.ref",
    "Reference",
    "notFound",
    "reader",
    "writer",
    "admin",
    ".personal",
    "unset",
  ])
    assert.ok(words.includes(decision), decision);
  // what 0.2 cannot do yet is said on the page, not hidden
  assert.match(words, /0\.2 has no call that reports a reference['’]s state/);
  const md = readFileSync(
    join(dist, "..", "src", "content", "docs", "docs", "how-it-works.md"),
    "utf8",
  );
  assert.ok(
    (md.match(/^```rust no_run$/gm) ?? []).length >= 2,
    "Rust snippets",
  );
  const lib = readFileSync(
    join(dist, "..", "..", "crates", "nocentraldb", "src", "lib.rs"),
    "utf8",
  );
  assert.ok(
    lib.includes(
      'include_str!("../../../site/src/content/docs/docs/how-it-works.md")',
    ),
    "the doc tests compile the page's Rust snippets",
  );
});

test("the erasure page is at /docs/concepts/erasure/, and the old address redirects to it", () => {
  const page = readFileSync(
    join(dist, "docs/concepts/erasure/index.html"),
    "utf8",
  );
  assert.match(page, /<h1[^>]*>Erasing a person<\/h1>/);
  const old = readFileSync(
    join(dist, "docs/concepts/shredding/index.html"),
    "utf8",
  );
  assert.match(
    old,
    /http-equiv="refresh"[^>]*url=\/docs\/concepts\/erasure\//i,
  );
  for (const p of docsPages())
    if (!p.includes("shredding"))
      assert.ok(
        !readFileSync(join(dist, p), "utf8").includes(
          "/docs/concepts/shredding/",
        ),
        `${p} links the old address`,
      );
});
