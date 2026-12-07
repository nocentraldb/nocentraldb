// The files that define a storage or wire format (NOC-835): the SQLite
// schemas and migrations on the device and the relay, the DynamoDB tables,
// indexes and attribute names, the frame and message encoders and decoders,
// the key record on the device, and the versions of these formats. A pull
// request that changes one carries the label `format`
// (check-format-files.mjs), and `.github/CODEOWNERS` owns every file in
// FORMAT_FILES (scripts/relay-deploy-workflow.test.mjs keeps the two equal).
// The relay's DynamoDB attribute names live in
// crates/ncdb-relay-aws/src/schema.rs, so that a rename shows there.
//
// FORMAT_FILES holds the files that define a format and little else: any
// changed line counts. LINE_RULES holds files that define a format beside
// other code, such as a view's table next to the fold that fills it: only a
// changed line that the rule's pattern matches counts there.

/** Files of which any change is a format change. */
export const FORMAT_FILES = [
  // SQLite on the device: the view's tables, its version in `meta`, the
  // migration in place, what an older core's view gains, the stored lock.
  "crates/ncdb-core/src/view/schema.rs",
  "crates/ncdb-core/src/view/migrate.rs",
  "crates/ncdb-core/src/view/upgrade.rs",
  "crates/ncdb-core/src/view/stored_lock.rs",
  // SQLite on the relay.
  "crates/ncdb-relay/src/sqlite/schema.rs",
  // DynamoDB tables and indexes.
  "infra/aws/src/relay.ts",
  "crates/ncdb-relay-aws/src/schema.rs",
  "crates/ncdb-relay-lambda/src/dynamo.rs",
  // Frame and message encoders and decoders.
  "crates/ncdb-core/src/change.rs",
  "crates/ncdb-core/src/change/fields.rs",
  "crates/ncdb-core/src/change/frame.rs",
  "crates/ncdb-core/src/change/stream.rs",
  "crates/ncdb-core/src/field_op.rs",
  "crates/ncdb-core/src/writer_model.rs",
  "crates/ncdb-core/src/admission.rs",
  "crates/ncdb-core/src/mailbox.rs",
  "crates/ncdb-core/src/mailbox/seal.rs",
  "crates/ncdb-core/src/pairing.rs",
  "crates/ncdb-core/src/membership/body.rs",
  "crates/ncdb-core/src/membership/certificate.rs",
  "crates/ncdb-core/src/membership/statement.rs",
  "crates/ncdb-core/src/rich_text/edit.rs",
  "crates/ncdb-core/src/rich_text/document.rs",
  "crates/ncdb-core/src/rich_text/state/codec.rs",
  "crates/ncdb-plugin/src/cbor.rs",
  "crates/ncdb-plugin/src/data.rs",
  "crates/ncdb-relay/src/wire.rs",
  "crates/ncdb-relay/src/wire/pairing.rs",
  "crates/ncdb-relay/src/record.rs",
  "crates/nocentraldb/src/sync/wire.rs",
  "crates/nocentraldb/src/sync/wire/pairing.rs",
  // The key record on the device: its encoding, sealed in the browser, and
  // the IndexedDB database that keeps it there.
  "crates/nocentraldb/src/keys/mod.rs",
  "crates/nocentraldb/src/keys/browser/mod.rs",
  "crates/nocentraldb/src/keys/browser/indexeddb.rs",
];

/** Files where only a changed line that `line` matches is a format change. */
export const LINE_RULES = [
  {
    why: "a line of SQL DDL",
    line: /\b(CREATE\s+(UNIQUE\s+)?(TABLE|INDEX)|ALTER\s+TABLE|DROP\s+(TABLE|INDEX))\b/i,
    paths: [
      "crates/ncdb-core/src/view/accounts.rs",
      "crates/ncdb-core/src/view/ad_hoc.rs",
      "crates/ncdb-core/src/view/joined.rs",
      "crates/ncdb-core/src/view/origin.rs",
      "crates/ncdb-core/src/view/pending_links.rs",
      "crates/ncdb-core/src/view/pending_moves.rs",
      "crates/ncdb-core/src/view/person_key_records.rs",
      "crates/ncdb-core/src/view/rich_text_lease.rs",
      "crates/ncdb-core/src/view/shreds_held.rs",
    ],
  },
  {
    why: "a format's version",
    line: /\bpub\s+const\s+FORMAT\b/,
    paths: ["crates/ncdb-core/src/view/mod.rs"],
  },
];

/** Whether any change to `path` is a format change. */
export const matches = (path) => FORMAT_FILES.includes(path);

/** The rules that look at the changed lines of `path`. */
const rulesFor = (path) => LINE_RULES.filter((r) => r.paths.includes(path));

/**
 * The files of a unified diff (`git diff --no-renames`), each with its
 * changed lines, added and removed alike. A deleted file is named by its old
 * path, every other by its new one.
 */
export function parseDiff(text) {
  const files = [];
  let file = null;
  // The header ends at the first hunk: after it, a line that starts with
  // `--- ` or `+++ ` is a removed `-- ` or an added `++ ` line.
  let header = false;
  for (const line of text.split("\n")) {
    if (line.startsWith("diff --git ")) {
      // Without renames both sides name one path: `a/<path> b/<path>`.
      const both = line.slice("diff --git ".length);
      const half = both.slice(2, (both.length - 1) / 2);
      file = { path: both === `a/${half} b/${half}` ? half : null, lines: [] };
      files.push(file);
      header = true;
    } else if (!file) {
    } else if (line.startsWith("@@")) {
      header = false;
    } else if (header && (line.startsWith("--- ") || line.startsWith("+++ "))) {
      const name = line.slice(4).replace(/\t.*$/, "");
      if (name !== "/dev/null") file.path = name.replace(/^[ab]\//, "");
    } else if (
      !header &&
      (line.startsWith("+") || line.startsWith("-")) &&
      file.path !== null
    ) {
      file.lines.push(line.slice(1));
    }
  }
  return files.filter((f) => f.path !== null);
}

/** The format changes of a unified diff, as `{ path, why }`. */
export function formatChanges(diff) {
  const out = [];
  for (const { path, lines } of parseDiff(diff)) {
    if (matches(path)) {
      out.push({ path, why: "a file that defines a format" });
      continue;
    }
    for (const rule of rulesFor(path)) {
      if (lines.some((line) => rule.line.test(line))) {
        out.push({ path, why: rule.why });
        break;
      }
    }
  }
  return out;
}
