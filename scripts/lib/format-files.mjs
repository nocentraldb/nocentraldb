// The files that define a storage or wire format (NOC-835): the SQLite
// schemas and migrations on the device and the relay, the DynamoDB tables and
// indexes, the frame and message encoders and decoders, and the versions of
// these formats. A pull request that changes one carries the label `format`
// (check-format-files.mjs), and `.github/CODEOWNERS` owns the ones in the
// deployed crates (scripts/relay-deploy-workflow.test.mjs keeps the two
// equal).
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
export const matches = (_path) => false;
