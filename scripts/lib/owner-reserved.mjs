// Files the owner reviews by AI_POLICY: key handling and cryptography
// (NOC-403). `.github/CODEOWNERS` owns each in a block of its own, and
// scripts/relay-deploy-workflow.test.mjs keeps that block equal to this
// list. An entry that ends in `/` is a directory, and covers every file
// under it. Every file that holds, makes, derives, stores, deletes or
// verifies keys or secrets, or verifies signatures or memberships, is
// listed. scripts/owner-reserved.test.mjs fails when a file of the core
// crates, the relay server or the Rust SDK does any of that and is neither
// listed nor an exception.
export const KEY_AND_CRYPTO = [
  // The core: keys, seals, signatures and their checks.
  "crates/ncdb-core/src/keys.rs",
  "crates/ncdb-core/src/one_key.rs",
  "crates/ncdb-core/src/envelope.rs",
  "crates/ncdb-core/src/seal.rs",
  "crates/ncdb-core/src/checks.rs",
  "crates/ncdb-core/src/receive.rs",
  "crates/ncdb-core/src/admission.rs",
  "crates/ncdb-core/src/mailbox.rs",
  "crates/ncdb-core/src/mailbox/seal.rs",
  "crates/ncdb-core/src/pairing.rs",
  "crates/ncdb-core/src/personal.rs",
  "crates/ncdb-core/src/recovery.rs",
  "crates/ncdb-core/src/membership/accounts.rs",
  "crates/ncdb-core/src/membership/body.rs",
  "crates/ncdb-core/src/membership/certificate.rs",
  "crates/ncdb-core/src/membership/current.rs",
  "crates/ncdb-core/src/membership/extend.rs",
  "crates/ncdb-core/src/membership/genesis.rs",
  "crates/ncdb-core/src/membership/input.rs",
  "crates/ncdb-core/src/membership/key_chain.rs",
  "crates/ncdb-core/src/membership/person_key.rs",
  "crates/ncdb-core/src/membership/person_key_wrap.rs",
  "crates/ncdb-core/src/membership/person_keys.rs",
  "crates/ncdb-core/src/membership/resolve.rs",
  "crates/ncdb-core/src/view/fold.rs",
  "crates/ncdb-core/src/view/mod.rs",
  "crates/ncdb-core/src/membership/rights.rs",
  "crates/ncdb-core/src/membership/statement.rs",
  // The relay, its Lambda function and its server.
  "crates/ncdb-relay/src/auth.rs",
  "crates/ncdb-relay/src/relay.rs",
  "crates/ncdb-relay/src/admission.rs",
  "crates/ncdb-relay/src/pairing.rs",
  "crates/ncdb-relay/src/keys.rs",
  "crates/ncdb-relay/src/large.rs",
  "crates/ncdb-relay-lambda/src/handler.rs",
  "crates/ncdb-relay-server/src/connection.rs",
  "crates/ncdb-relay-server/src/local.rs",
  "crates/ncdb-relay-server/src/main.rs",
  // The Rust SDK.
  "crates/nocentraldb/src/keys/",
  "crates/nocentraldb/src/account/handle.rs",
  "crates/nocentraldb/src/account/mod.rs",
  "crates/nocentraldb/src/account/renew.rs",
  "crates/nocentraldb/src/options.rs",
  "crates/nocentraldb/src/personal.rs",
  "crates/nocentraldb/src/db.rs",
  "crates/nocentraldb/src/delete.rs",
  "crates/nocentraldb/src/browser/mod.rs",
  "crates/nocentraldb/src/erasures.rs",
  "crates/nocentraldb/src/erase.rs",
  "crates/nocentraldb/src/split.rs",
  "crates/nocentraldb/src/pairing.rs",
  "crates/nocentraldb/src/mailbox/mod.rs",
  "crates/nocentraldb/src/mailbox/incoming.rs",
  "crates/nocentraldb/src/mailbox/pending.rs",
  "crates/nocentraldb/src/mailbox/request.rs",
  "crates/nocentraldb/src/members/mod.rs",
  "crates/nocentraldb/src/members/statement.rs",
  "crates/nocentraldb/src/members/batch.rs",
  "crates/nocentraldb/src/members/change.rs",
  "crates/nocentraldb/src/members/invitation.rs",
  "crates/nocentraldb/src/members/rotate.rs",
  "crates/nocentraldb/src/space.rs",
  "crates/nocentraldb/src/sync/session.rs",
  "crates/nocentraldb/src/sync/acknowledge.rs",
  "crates/nocentraldb/src/sync/person_keys.rs",
];

/** Whether `path` is on the list. */
export const reserved = (path) =>
  KEY_AND_CRYPTO.some((entry) =>
    entry.endsWith("/") ? path.startsWith(entry) : path === entry,
  );

/**
 * Files of the core crates, the relay server or the Rust SDK that the test's
 * marker matches but that only draw public ids, nonces or jitter, read a
 * public key as an id, or re-export, each with what it does.
 */
export const CRYPTO_EXCEPTIONS = {
  "crates/ncdb-core/src/ids.rs":
    "draws random object, space and change ids from the secure generator; an id is public, not a secret",
  "crates/ncdb-core/src/model_lock/mod.rs":
    "draws a random model id from the secure generator; a model id is public, not a secret",
  "crates/ncdb-core/src/rich_text/anchor/mod.rs":
    "draws a random read version for the anchor cache; it names a cached reading, not a secret",
  "crates/ncdb-core/src/view/rich_text_lease.rs":
    "draws a random nonce for a rich-text client id lease; it keeps client ids apart, not a secret",
  "crates/ncdb-core/src/membership/mod.rs":
    "re-exports the membership functions; the files that define them are on the list",
  "crates/nocentraldb/src/admission.rs":
    "reads the account's public recovery key as its identity, to show it in hex; it holds no secret",
  "crates/nocentraldb/src/mailbox/scanned.rs":
    "reads the account's public recovery key as the mailbox's identity; it holds no secret",
  "crates/nocentraldb/src/lib.rs":
    "re-exports the SDK's types, RecoveryCode among them; the files that define them are on the list",
  "crates/ncdb-relay/src/sqlite.rs":
    "draws a random relay epoch for the SQLite backend; the epoch names a generation of the relay's data, not a secret",
  "crates/ncdb-relay-aws/src/item.rs":
    "draws random jitter for a retry's pause; it spreads contending writes, not a secret",
  "crates/ncdb-relay-aws/src/keys.rs":
    "draws a random relay epoch for the AWS backend; the epoch names a generation of the relay's data, not a secret",
  "crates/ncdb-relay-lambda/src/harness/mod.rs":
    "the test harness that drives the Lambda function locally; it is not deployed",
  "crates/nocentraldb/src/encode.rs":
    "draws a random nonce for the rich-text client id of a field's first document; it keeps client ids apart, not a secret",
  "crates/nocentraldb/src/sync/merge.rs":
    "draws a random delay before a rotation; the delay spreads members apart, not a secret",
  "crates/nocentraldb/src/sync/run.rs":
    "draws a random fraction for a retry's backoff; it spreads reconnects, not a secret",
};
