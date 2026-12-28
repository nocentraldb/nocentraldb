// The files that define a storage or wire format (NOC-835): the SQLite
// schemas and migrations on the device and the relay, the DynamoDB tables
// and indexes, the frame and message encoders and decoders, the keys' and
// the model lock's encodings, the texts carried between devices, the test
// vectors that pin these formats, and the versions of these formats. When
// unsure whether a file defines a format, list it: listing too much costs
// only a label. A pull request that changes one carries the label `format`
// (check-format-files.mjs), and `.github/CODEOWNERS` owns every file on the
// list (scripts/relay-deploy-workflow.test.mjs keeps the two equal).
// scripts/format-files.test.mjs fails when a file of the core crates or the
// Rust SDK carries a format marker and is neither listed nor an exception.
//
// FORMAT_FILES holds the files that define a format and little else: any
// changed line counts. An entry that ends in `/` is a directory, and covers
// every file under it. LINE_RULES holds files that define a format beside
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
  // On AWS: each message as base64 in a text frame, and a large change's
  // frame in S3 under its upload's key; the server's URLs for large changes.
  "crates/ncdb-relay-lambda/src/event.rs",
  "crates/ncdb-relay-lambda/src/s3.rs",
  "crates/ncdb-relay-server/src/http.rs",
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
  "crates/ncdb-core/src/rich_text/update.rs",
  // The change id, a hash over the frame version and the header's bytes.
  "crates/ncdb-core/src/ids.rs",
  // The key envelope, the sealed change and its padding, the person-key
  // record's wrapped bytes, the sealed personal value, the sealed file of a
  // stored file and its file id, the stored file's reference with its file
  // key, the recovery code.
  "crates/ncdb-core/src/envelope.rs",
  "crates/ncdb-core/src/seal.rs",
  "crates/ncdb-core/src/membership/person_key_wrap.rs",
  "crates/ncdb-core/src/personal.rs",
  "crates/ncdb-core/src/sealed_file.rs",
  "crates/ncdb-core/src/file_reference.rs",
  // Where a member keeps its stored files, beside the database.
  "crates/ncdb-core/src/file_store/layout.rs",
  "crates/ncdb-core/src/recovery.rs",
  "crates/ncdb-core/src/recovery/bip39-english.txt",
  // A fingerprint shown as words, which two devices show and compare.
  "crates/ncdb-core/src/fingerprint_words.rs",
  "crates/ncdb-core/src/fingerprint_words/",
  // model.lock.json, with its own format number.
  "crates/ncdb-core/src/model_lock/",
  "crates/ncdb-plugin/src/cbor.rs",
  "crates/ncdb-plugin/src/data.rs",
  "crates/ncdb-relay/src/wire.rs",
  "crates/ncdb-relay/src/wire/file.rs",
  "crates/ncdb-relay/src/wire/pairing.rs",
  "crates/ncdb-relay/src/wire/person_keys.rs",
  "crates/ncdb-relay/src/record.rs",
  "crates/ncdb-relay-aws/src/item.rs",
  "crates/nocentraldb/src/sync/wire.rs",
  "crates/nocentraldb/src/sync/wire/pairing.rs",
  "crates/nocentraldb/src/sync/wire/person_keys.rs",
  "crates/nocentraldb/src/sync/wire/files.rs",
  // The texts carried between devices: the invitation, the erasure request
  // and its sign-off.
  "crates/nocentraldb/src/members/invitation.rs",
  "crates/ncdb-relay-server/src/invitation.rs",
  "crates/nocentraldb/src/erase.rs",
  // The account signature an app carries to whoever verifies it, as both
  // SDKs make and read it (RFC 0003, "Account signature"; NOC-862).
  "crates/nocentraldb/src/account/signature.rs",
  "packages/sdk/src/signature.ts",
  // The key record on the device: its encoding, in a key file, in the
  // platform keystore, and sealed in the browser's IndexedDB.
  "crates/nocentraldb/src/keys/",
  // The test vectors that pin these formats, and the scripts that make them.
  "docs/rfc/vectors/",
];

/** Files where only a changed line that `line` matches is a format change. */
export const LINE_RULES = [
  {
    why: "a line of SQL DDL",
    line: /\b(CREATE\s+(UNIQUE\s+)?(TABLE|INDEX)|ALTER\s+TABLE|DROP\s+(TABLE|INDEX))\b/i,
    paths: [
      "crates/ncdb-core/src/view/accounts.rs",
      "crates/ncdb-core/src/view/ad_hoc.rs",
      "crates/ncdb-core/src/view/file_references.rs",
      "crates/ncdb-core/src/view/joined.rs",
      "crates/ncdb-core/src/view/origin.rs",
      "crates/ncdb-core/src/view/pairing_challenges.rs",
      "crates/ncdb-core/src/view/pairing_spaces.rs",
      "crates/ncdb-core/src/view/pending_links.rs",
      "crates/ncdb-core/src/view/pending_moves.rs",
      "crates/ncdb-core/src/view/person_key_records.rs",
      "crates/ncdb-core/src/view/rich_text_lease.rs",
      "crates/ncdb-core/src/view/shreds_held.rs",
      "crates/ncdb-core/src/view/stored_files.rs",
    ],
  },
  {
    why: "a format's version",
    line: /\bpub\s+const\s+FORMAT\b/,
    paths: ["crates/ncdb-core/src/view/mod.rs"],
  },
];

/** Whether any change to `path` is a format change under `entries`. */
export const matches = (path, entries = FORMAT_FILES) =>
  entries.some((entry) =>
    entry.endsWith("/") ? path.startsWith(entry) : path === entry,
  );

/** This list's own path, as a pull request's diff names it. */
export const LIST_PATH = "scripts/lib/format-files.mjs";

/** An added line of the list that holds one quoted path, as its entries do. */
const ENTRY = /^\s*"([^"\s]+)",?\s*$/;

/**
 * The entries a pull request adds to this list (NOC-959), read from the
 * added lines of its diff as text: the format-label workflow runs main's
 * copy of this file and never the pull request's. Every added entry counts
 * as one of FORMAT_FILES, even one the pull request adds to LINE_RULES:
 * listing too much costs only a label. A removed entry is ignored, so a
 * pull request can only add to main's list, never drop a file from it.
 */
export const addedEntries = (files) =>
  files
    .filter((f) => f.path === LIST_PATH)
    .flatMap((f) => f.added)
    .map((line) => ENTRY.exec(line)?.[1])
    .filter((entry) => entry !== undefined);

/** The rules that look at the changed lines of `path`. */
const rulesFor = (path) => LINE_RULES.filter((r) => r.paths.includes(path));

/**
 * The files of a unified diff (`git diff --no-renames`), each with its
 * changed lines, added and removed alike, and its added lines alone in
 * `added`. A deleted file is named by its old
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
      file = {
        path: both === `a/${half} b/${half}` ? half : null,
        lines: [],
        added: [],
      };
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
      if (line.startsWith("+")) file.added.push(line.slice(1));
    }
  }
  return files.filter((f) => f.path !== null);
}

/** The format changes of a unified diff, as `{ path, why }`. */
export function formatChanges(diff) {
  const files = parseDiff(diff);
  const added = addedEntries(files);
  const entries = [...FORMAT_FILES, ...added];
  const out = added.map((entry) => ({
    path: LIST_PATH,
    why: `adds ${entry} to the format list`,
  }));
  for (const { path, lines } of files) {
    if (matches(path, entries)) {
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

/**
 * Files of the core crates or the Rust SDK that carry a format marker but
 * define no format, each with why (scripts/format-files.test.mjs).
 */
export const MARKER_EXCEPTIONS = {
  "crates/nocentraldb/src/bridge/native.rs":
    "its VERSION is the crate's release version, which a page's SDK must send to the Tauri plugin's bridge (they release in lockstep); it versions the release, not a stored or wire format",
};
