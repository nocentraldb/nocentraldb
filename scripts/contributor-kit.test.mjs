// Asserts the contributor kit (mt08.yc1s): the issue forms, the RFC feedback
// discussion form, the issue chooser config and the pull request template have
// the shape GitHub accepts and the fields and labels the kit promises; every
// kit file lies on the fragment allowlist, so the kit itself never needs a
// change fragment; the fragment example in CONTRIBUTING.md passes the
// fragment schema; and every relative link in the kit's Markdown resolves to a
// file, and to a heading when it names one; and the task table of
// docs/repository.md and its block of uncached `moon run` commands list every
// task the gate runs.
//
// GitHub validates issue forms only when it renders them. These checks catch
// the usual mistakes before that: a missing top-level key, an unknown element
// type, a duplicate or malformed id, a dropdown without options, a label typo.
import assert from "node:assert/strict";
import { existsSync, globSync, readFileSync } from "node:fs";
import { basename, dirname, join, normalize } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";
import { ALLOWLIST } from "./release/check-fragments.mjs";
import { validateFragment } from "./release/lib/fragments.mjs";
import { matchesAny } from "./release/lib/glob.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const yaml = (path) => parse(read(path));

const ISSUE_FORMS = [
  ".github/ISSUE_TEMPLATE/bug_report.yml",
  ".github/ISSUE_TEMPLATE/feedback.yml",
  ".github/ISSUE_TEMPLATE/milestone_offer.yml",
];
const DISCUSSION_FORM = ".github/DISCUSSION_TEMPLATE/rfc-feedback.yml";
const CHOOSER = ".github/ISSUE_TEMPLATE/config.yml";
const PR_TEMPLATE = ".github/PULL_REQUEST_TEMPLATE.md";
const RFC_INDEX = "docs/rfc/README.md";
const REPOSITORY = "docs/repository.md";
const MARKDOWN = [
  "CONTRIBUTING.md",
  "README.md",
  REPOSITORY,
  ".github/AI_POLICY.md",
  ".github/SECURITY.md",
  ".github/CODE_OF_CONDUCT.md",
  PR_TEMPLATE,
  RFC_INDEX,
];
const KIT = [...MARKDOWN, ...ISSUE_FORMS, DISCUSSION_FORM, CHOOSER];

const ELEMENT_TYPES = [
  "markdown",
  "textarea",
  "input",
  "dropdown",
  "checkboxes",
];
const ID = /^[A-Za-z0-9_-]+$/;

/** The body of a form, checked against GitHub's form schema. */
function checkBody(path, body) {
  assert.ok(Array.isArray(body) && body.length > 0, `${path}: empty body`);
  const ids = new Set();
  for (const element of body) {
    assert.ok(
      ELEMENT_TYPES.includes(element.type),
      `${path}: unknown element type ${element.type}`,
    );
    if (element.type === "markdown") {
      assert.equal(typeof element.attributes?.value, "string", path);
      continue;
    }
    assert.match(element.id ?? "", ID, `${path}: element without a valid id`);
    assert.ok(!ids.has(element.id), `${path}: duplicate id ${element.id}`);
    ids.add(element.id);
    assert.equal(typeof element.attributes?.label, "string", element.id);
    if (element.type === "dropdown" || element.type === "checkboxes") {
      const options = element.attributes.options;
      assert.ok(Array.isArray(options) && options.length > 0, element.id);
    }
  }
}

/** The non-markdown elements of a form, by id. */
const fields = (form) =>
  Object.fromEntries(
    form.body.filter((e) => e.type !== "markdown").map((e) => [e.id, e]),
  );
const required = (element) => element.validations?.required === true;

test("every kit file exists and lies on the fragment allowlist", () => {
  for (const path of KIT) {
    assert.ok(existsSync(join(root, path)), `${path} is missing`);
    assert.ok(matchesAny(path, ALLOWLIST), `${path} would need a fragment`);
  }
});

test("the issue forms follow GitHub's issue form schema", () => {
  for (const path of ISSUE_FORMS) {
    const form = yaml(path);
    assert.equal(typeof form.name, "string", `${path}: name`);
    assert.equal(typeof form.description, "string", `${path}: description`);
    checkBody(path, form.body);
  }
});

test("the bug report requires what happened, a reproduction, version, OS and component", () => {
  const form = yaml(".github/ISSUE_TEMPLATE/bug_report.yml");
  assert.deepEqual(form.labels, ["needs triage"]);
  const f = fields(form);
  for (const id of [
    "what-happened",
    "reproduction",
    "version",
    "os",
    "component",
  ]) {
    assert.ok(f[id], `bug_report: no field ${id}`);
    assert.ok(required(f[id]), `bug_report: ${id} is not required`);
  }
  assert.deepEqual(f.component.attributes.options, [
    "core",
    "Rust SDK",
    "TS SDK",
    "CLI",
    "relay",
    "docs",
  ]);
  assert.ok(f["rfc-promise"], "bug_report: no RFC promise field");
  assert.ok(!required(f["rfc-promise"]), "the RFC promise is optional");
  assert.equal(f["help-fix"]?.type, "checkboxes");
  assert.ok(!required(f["help-fix"].attributes.options[0]));
  const asked = JSON.stringify(form).toLowerCase();
  assert.ok(!/full name|affiliation/.test(asked), "never ask for identity");
});

// The owner, 2026-12-12 (NOC-920): people use the current version and tell us,
// through issues, what does not work well and what is missing.
test("the feedback form asks what did not work well and what is missing", () => {
  const form = yaml(".github/ISSUE_TEMPLATE/feedback.yml");
  assert.deepEqual(form.labels, ["needs triage"]);
  const labels = form.body
    .filter((e) => e.type !== "markdown")
    .map((e) => e.attributes.label);
  assert.ok(labels.includes("What did not work well?"), labels.join(", "));
  assert.ok(labels.includes("What is missing?"), labels.join(", "));
  const asked = JSON.stringify(form).toLowerCase();
  assert.ok(!/full name|affiliation/.test(asked), "never ask for identity");
});

test("CONTRIBUTING.md wants feedback from use through issues most, before RFC feedback", () => {
  const text = read("CONTRIBUTING.md");
  const asks = /\n## What we ask for\n([\s\S]*?)(?=\n## )/.exec(text);
  assert.ok(asks, "CONTRIBUTING.md has no What we ask for section");
  const first = asks[1].split("\n").find((line) => line.startsWith("1. "));
  assert.ok(first, "the list has no first item");
  assert.match(first, /current version/i);
  assert.match(first, /issue/i);
  assert.match(first, /want most/i);
  assert.doesNotMatch(first, /RFC/);
  const rfc = asks[1].split("\n").find((line) => /RFC feedback/.test(line));
  assert.ok(rfc, "the list no longer names RFC feedback");
  assert.doesNotMatch(rfc, /want most/i);
});

test("CONTRIBUTING.md does not say that nothing is released", () => {
  assert.doesNotMatch(read("CONTRIBUTING.md"), /nothing is released/i);
});

test("the milestone offer asks for milestone, experience, approach and time frame", () => {
  const form = yaml(".github/ISSUE_TEMPLATE/milestone_offer.yml");
  assert.deepEqual(form.labels, ["milestone-offer"]);
  const f = fields(form);
  for (const id of ["milestone", "experience", "approach", "timeframe"]) {
    assert.ok(f[id], `milestone_offer: no field ${id}`);
  }
});

test("the RFC feedback discussion form follows the discussion form schema", () => {
  const form = yaml(DISCUSSION_FORM);
  for (const key of Object.keys(form)) {
    assert.ok(["title", "labels", "body"].includes(key), `unknown key ${key}`);
  }
  checkBody(DISCUSSION_FORM, form.body);
  const f = fields(form);
  for (const id of ["rfc", "feedback", "situation", "breaks"]) {
    assert.ok(f[id], `rfc-feedback: no field ${id}`);
  }
  assert.ok(required(f.rfc) && required(f.feedback));
  assert.ok(!/0001/.test(form.title), "the form's title fits every RFC");
});

test("the RFC index lists every RFC and says where feedback goes", () => {
  const index = read(RFC_INDEX);
  const rfcs = globSync("docs/rfc/[0-9][0-9][0-9][0-9]-*.md", { cwd: root });
  assert.ok(rfcs.length > 0, "no RFCs found");
  for (const rfc of rfcs) {
    assert.ok(index.includes(`](${basename(rfc)})`), `index omits ${rfc}`);
  }
  assert.ok(anchors(index).has("giving-feedback"), "no Giving feedback");
  assert.ok(
    index.includes("/discussions/categories/rfc-feedback"),
    "the index links the RFC feedback category",
  );
});

test("the issue chooser disables blank issues and links security and discussions, not RFC feedback", () => {
  const config = yaml(CHOOSER);
  assert.equal(config.blank_issues_enabled, false);
  const links = config.contact_links;
  for (const link of links) {
    for (const key of ["name", "url", "about"]) {
      assert.equal(typeof link[key], "string", `contact link ${key}`);
    }
  }
  const urls = links.map((l) => l.url);
  const repo = "https://github.com/nocentraldb/nocentraldb";
  assert.ok(urls.includes(`${repo}/security/advisories/new`));
  assert.ok(urls.includes(`${repo}/discussions`));
  // The chooser is the landing page's feedback entry: feedback from use, not
  // comments on the RFCs (the owner, 2026-12-12, NOC-920).
  assert.ok(
    !urls.some((url) => url.includes("docs/rfc/")),
    "the chooser links RFC feedback",
  );
});

test("the pull request template has its sections, in order", () => {
  const headings = read(PR_TEMPLATE)
    .split("\n")
    .filter((line) => line.startsWith("## "));
  assert.deepEqual(headings, [
    "## Format change",
    "## Summary",
    "## How it is implemented",
    "## How it was tested",
    "## Change fragment",
    "## Security considerations",
  ]);
  const text = read(PR_TEMPLATE);
  assert.ok(!/\bnobody\b/i.test(text), "no 'nobody answers review' option");
  assert.match(text, /Follow-up:/);
});

test("the pull request template opens with the before/after box of a format change (NOC-835)", () => {
  const text = read(PR_TEMPLATE);
  const box = text.slice(
    text.indexOf("## Format change"),
    text.indexOf("## Summary"),
  );
  assert.match(box, /No format change\./);
  assert.match(box, /label `format`/);
  for (const line of [
    "> **Today:**",
    "> **Afterwards:**",
    "> **Old data and old clients:**",
    "> **Rollback:**",
  ]) {
    assert.ok(box.includes(line), `the box has the line ${line}`);
  }
});

/** The text under one `## ` heading of the pull request template. */
test("the AI policy says when pm may merge without a person's review, by its exceptions' names (NOC-780)", () => {
  const policy = read(".github/AI_POLICY.md");
  assert.match(policy, /first exception: a decided design/i);
  assert.match(policy, /decided RFC/);
  assert.match(policy, /daily note/);
  assert.match(policy, /second exception: a beta's release notes/i);
  assert.match(policy, /notes of a stable release/);
});

test("the first exception covers tests and RFC-following fixes, but not what stays with the owner (NOC-403)", () => {
  const policy = read(".github/AI_POLICY.md");
  assert.match(policy, /only adds or changes tests/);
  assert.match(policy, /fails without it/);
  for (const reserved of [
    "key handling and cryptography",
    "the wire format and the on-disk format",
    "public API names and types in the SDKs",
    "erasure",
    "labelled security",
    "gates, CI and release workflows",
  ]) {
    assert.ok(policy.includes(reserved), `the owner keeps ${reserved}`);
  }
  const config = read("factory/CONFIG.md");
  assert.match(config, /only adds or changes tests/);
  assert.match(config, /NOC-403/);
  assert.match(read("factory/roles/pm.md"), /at most twice a day/);
});

test("CONFIG.md and the release runbook let pm merge a beta's notes without the owner", () => {
  assert.match(read("factory/CONFIG.md"), /beta's release notes/);
  const runbook = read("docs/release-management.md");
  assert.match(runbook, /pm merges it without the owner/);
  assert.match(runbook, /names the exception in a comment/);
});

const prSection = (heading) => {
  const text = `\n${read(PR_TEMPLATE)}`;
  const start = text.indexOf(`\n## ${heading}\n`);
  assert.ok(start >= 0, `no section ${heading}`);
  const body = text.slice(start + heading.length + 5);
  const end = body.indexOf("\n## ");
  return end < 0 ? body : body.slice(0, end);
};

test("the pull request template's Summary asks for the goal and how it is reached", () => {
  const summary = prSection("Summary");
  assert.match(summary, /goal/i);
  assert.match(summary, /how .*reach/i);
  assert.match(summary, /Closes #123/, "the issue or RFC reference stays");
});

test("the pull request template asks for approaches and affected packages, not files", () => {
  const implemented = prSection("How it is implemented");
  assert.match(implemented, /approach/i);
  assert.match(implemented, /affected packages/i);
  assert.match(implemented, /no list of files/i);
});

test("the pull request template asks for kinds of tests and what they prove, not commands", () => {
  const tested = prSection("How it was tested");
  assert.match(tested, /kinds? of tests?/i);
  assert.match(tested, /existing tests/i);
  assert.match(tested, /prove/i);
  assert.match(tested, /no command/i);
  assert.match(tested, /actually ran/i, "only what was actually run");
  assert.ok(
    !/the command, and what it printed/i.test(tested),
    "no request for command transcripts",
  );
});

test("the pull request template has no section for open points", () => {
  const text = read(PR_TEMPLATE);
  assert.ok(!/^## Open/im.test(text), "no Open section");
});

/** GitHub's heading anchor: lower case, punctuation dropped, spaces to dashes. */
const slug = (heading) =>
  heading
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/g, "-");
const anchors = (markdown) =>
  new Set(
    markdown
      .split("\n")
      .filter((line) => /^#{1,6} /.test(line))
      .map((line) => slug(line.replace(/^#+ /, ""))),
  );

test("every relative link in the kit resolves, anchors included", () => {
  for (const path of MARKDOWN) {
    const text = read(path).replace(/```[\s\S]*?```/g, "");
    for (const [, target] of text.matchAll(/\]\(([^)\s]+)\)/g)) {
      if (/^[a-z]+:/.test(target)) continue;
      const [file, anchor] = target.split("#");
      const resolved = file ? normalize(join(dirname(path), file)) : path;
      assert.ok(existsSync(join(root, resolved)), `${path}: ${target}`);
      if (anchor && resolved.endsWith(".md")) {
        assert.ok(
          anchors(read(resolved)).has(anchor),
          `${path}: no heading #${anchor} in ${resolved}`,
        );
      }
    }
  }
});

test("the fragment example in CONTRIBUTING.md passes the fragment schema", () => {
  const example = /```md\n([\s\S]*?)```/.exec(read("CONTRIBUTING.md"));
  assert.ok(example, "CONTRIBUTING.md shows no fragment example");
  assert.deepEqual(validateFragment("example", example[1]), []);
});

test("the README has a Contributing section that links the kit", () => {
  const readme = read("README.md");
  const section = /\n## Contributing\n([\s\S]*?)(?=\n## |$)/.exec(readme);
  assert.ok(section, "README.md has no Contributing section");
  for (const target of [
    "CONTRIBUTING.md",
    ".github/AI_POLICY.md",
    ".github/SECURITY.md",
    ".github/CODE_OF_CONDUCT.md",
  ]) {
    assert.ok(section[1].includes(`](${target})`), `README links ${target}`);
  }
});

// The task table of docs/repository.md ("What each project's `gates` task
// runs") and its
// block of uncached `moon run` commands name every task the gate runs, per
// project: the deps of each project's `gates` task, inherited from
// .moon/tasks/<language>.yml or its own moon.yml, and the tasks of another
// project those deps need (e.g. repo:wasm-runner). A gate task that either
// leaves out fails these tests.
const PROJECT_GLOBS = ["moon.yml", "crates/*/moon.yml", "packages/*/moon.yml"];

function gateTasks() {
  const inherited = {};
  for (const file of globSync(".moon/tasks/*.yml", { cwd: root })) {
    const config = yaml(file);
    inherited[config.inheritedBy.language] = config.tasks;
  }
  const projects = {};
  for (const file of PROJECT_GLOBS.flatMap((p) => globSync(p, { cwd: root }))) {
    const config = yaml(file);
    const id = config.id ?? basename(dirname(join(root, file)));
    const own = config.tasks ?? {};
    projects[id] = { ...(inherited[config.language] ?? {}), ...own };
    const gates = [
      ...(inherited[config.language]?.gates?.deps ?? []),
      ...(own.gates?.deps ?? []),
    ];
    projects[id].gates = { deps: gates };
  }
  const listed = Object.fromEntries(
    Object.keys(projects).map((id) => [id, new Set()]),
  );
  for (const [id, tasks] of Object.entries(projects)) {
    for (const dep of tasks.gates.deps) {
      const name = dep.replace(/^~:/, "");
      listed[id].add(name);
      for (const next of tasks[name]?.deps ?? []) {
        const [project, task] = next.split(":");
        if (project !== "~") listed[project].add(task);
      }
    }
  }
  return listed;
}

test("the task table in docs/repository.md lists every gate task of every project", () => {
  const page = read(REPOSITORY);
  const table =
    /\n\| Project \| Tasks \|\n\| --- \| --- \|\n((?:\|.*\n)+)/.exec(page);
  assert.ok(table, `${REPOSITORY} has no task table`);
  const rows = table[1].trim().split("\n");
  for (const [id, tasks] of Object.entries(gateTasks())) {
    const row = rows.find((r) => r.split("|")[1].includes(`\`${id}\``));
    assert.ok(row, `the task table has no row for ${id}`);
    const cell = row.split("|").slice(2).join("|");
    for (const task of tasks) {
      assert.ok(
        cell.includes(`\`${task}\``),
        `the task table does not list ${id}:${task}`,
      );
    }
  }
});

test("docs/repository.md says a cold repo:wasm-runner builds wasm-bindgen-cli once", () => {
  assert.match(
    read(REPOSITORY),
    /`wasm-runner`[^|]*cold[^|]*`wasm-bindgen-cli`[^|]*once[^|]*about a minute/,
  );
});

test("the uncached gate commands in docs/repository.md cover every gate task of every project", () => {
  const block =
    /\nRunning one gate on its own, uncached:\n\n```sh\n([\s\S]*?)```/.exec(
      read(REPOSITORY),
    );
  assert.ok(block, `${REPOSITORY} has no block of uncached gate commands`);
  const lines = new Set(block[1].trim().split("\n"));
  for (const [id, tasks] of Object.entries(gateTasks())) {
    for (const task of tasks) {
      assert.ok(
        lines.has(`moon run ${id}:${task} --force`),
        `the uncached gate commands do not run ${id}:${task}`,
      );
    }
  }
});

test("agents read at start only the decisions that touch their ticket, and the factory's (NOC-83, NOC-717)", () => {
  for (const file of [
    "factory/roles/coder.md",
    "factory/roles/pm.md",
    "AGENTS.md",
    "factory/FACTORY.md",
  ]) {
    const text = read(file);
    assert.match(
      text,
      /pnpm decisions --topic factory/,
      `${file} names the factory's decisions`,
    );
    assert.match(text, /--ticket/, `${file} names --ticket`);
    assert.match(text, /--topic/, `${file} names --topic`);
    assert.match(text, /--rfc/, `${file} names --rfc`);
  }
});

test("pm may also merge a PR that carries out a decision, and dev tooling (NOC-83), naming the exception in a comment, not a box (NOC-780)", () => {
  const template = read(PR_TEMPLATE);
  const policy = read(".github/AI_POLICY.md");
  const config = read("factory/CONFIG.md");
  const pm = read("factory/roles/pm.md");
  assert.ok(!/- \[ \]/.test(template), "the template has no boxes to tick");
  assert.ok(!/^## Authorship/m.test(template), "no Authorship section");
  assert.match(policy, /third exception: carrying out a decision/i);
  assert.match(policy, /fourth exception: tooling/i);
  assert.match(policy, /names this exception/);
  assert.match(pm, /carries out a decision/);
  assert.match(pm, /changes only tooling/);
  assert.match(pm, /name the exception/i);
  assert.match(config, /carries out a decision/);
  assert.match(config, /tooling/);
  assert.match(config, /NOC-780/);
});

test("a decided-design PR may build a safe subset, and a departure goes to the owner as its own ticket (NOC-83)", () => {
  const pm = read("factory/roles/pm.md");
  const coder = read("factory/roles/coder.md");
  const policy = read(".github/AI_POLICY.md");
  assert.match(pm, /safe subset/);
  assert.match(policy, /safe subset/);
  assert.match(coder, /never decide a departure/i);
  assert.match(pm, /needs-owner ticket/);
});

test("a format change stands out, and pm merges the rest of the core (NOC-835)", () => {
  const policy = read(".github/AI_POLICY.md");
  assert.match(policy, /fifth exception: the core without a format change/i);
  assert.match(policy, /label `format`/);
  const config = read("factory/CONFIG.md");
  assert.match(config, /label `format`/);
  assert.match(config, /NOC-835/);
  assert.match(config, /scripts\/lib\/format-files\.mjs/);
  const pm = read("factory/roles/pm.md");
  assert.match(pm, /label `format`/);
  assert.match(pm, /core without a format change/);
  const coder = read("factory/roles/coder.md");
  assert.match(coder, /label `format`/);
  assert.match(coder, /repo:format-changes/);
  const coordinator = read("factory/roles/coordinator.md");
  assert.match(coordinator, /FORMAT/);
  assert.match(coordinator, /keine Formatänderung/);
});
