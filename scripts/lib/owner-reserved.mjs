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
  // Whole directories: membership and its checks, the view that folds and
  // keeps keys and shreds, the relay, and the SDK's members, mailbox, keys
  // and account.
  "crates/ncdb-core/src/membership/",
  "crates/ncdb-core/src/view/",
  "crates/ncdb-relay/src/",
  "crates/nocentraldb/src/members/",
  "crates/nocentraldb/src/mailbox/",
  "crates/nocentraldb/src/keys/",
  "crates/nocentraldb/src/account/",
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
  "crates/ncdb-core/src/sealed_file.rs",
  "crates/ncdb-core/src/file_reference.rs",
  "crates/ncdb-core/src/file_sealer.rs",
  "crates/ncdb-core/src/file_download.rs",
  "crates/ncdb-core/src/file_store/mod.rs",
  "crates/ncdb-core/src/recovery.rs",
  // The relay's AWS backend, its Lambda function and its server.
  "crates/ncdb-relay-aws/src/lib.rs",
  "crates/ncdb-relay-aws/src/keys.rs",
  "crates/ncdb-relay-aws/src/admission.rs",
  "crates/ncdb-relay-aws/src/pairing.rs",
  "crates/ncdb-relay-aws/src/pairing/challenge.rs",
  "crates/ncdb-relay-aws/src/pairing/sweep.rs",
  "crates/ncdb-relay-lambda/src/handler.rs",
  "crates/ncdb-relay-lambda/src/main.rs",
  "crates/ncdb-relay-lambda/src/settings.rs",
  "crates/ncdb-relay-server/src/connection.rs",
  "crates/ncdb-relay-server/src/local.rs",
  "crates/ncdb-relay-server/src/main.rs",
  // The Rust SDK.
  "crates/nocentraldb/src/browser/mod.rs",
  "crates/nocentraldb/src/browser/open.rs",
  "crates/nocentraldb/src/bridge/account.rs",
  "crates/nocentraldb/src/bridge/erase.rs",
  "crates/nocentraldb/src/bridge/erasures.rs",
  "crates/nocentraldb/src/bridge/mod.rs",
  "crates/nocentraldb/src/bridge/native.rs",
  "crates/nocentraldb/src/db.rs",
  "crates/nocentraldb/src/delete.rs",
  "crates/nocentraldb/src/elsewhere.rs",
  "crates/nocentraldb/src/encode.rs",
  "crates/nocentraldb/src/erase.rs",
  "crates/nocentraldb/src/erasures.rs",
  "crates/nocentraldb/src/object.rs",
  "crates/nocentraldb/src/options.rs",
  "crates/nocentraldb/src/pairing.rs",
  "crates/nocentraldb/src/pairing_agent.rs",
  "crates/nocentraldb/src/pairing_owed.rs",
  "crates/nocentraldb/src/pairing_recovery.rs",
  "crates/nocentraldb/src/person_key_entry.rs",
  "crates/nocentraldb/src/personal.rs",
  "crates/nocentraldb/src/space.rs",
  "crates/nocentraldb/src/space_state.rs",
  "crates/nocentraldb/src/split.rs",
  "crates/nocentraldb/src/status/mod.rs",
  "crates/nocentraldb/src/file_loads.rs",
  "crates/nocentraldb/src/stored_file.rs",
  "crates/nocentraldb/src/stored_file/large.rs",
  "crates/nocentraldb/src/stored_file/reader.rs",
  "crates/nocentraldb/src/stored_file/store.rs",
  "crates/nocentraldb/src/stored_file/store_lock.rs",
  "crates/nocentraldb/src/tx.rs",
  "crates/nocentraldb/src/sync/acknowledge.rs",
  "crates/nocentraldb/src/sync/finalize.rs",
  "crates/nocentraldb/src/sync/mod.rs",
  "crates/nocentraldb/src/sync/person_keys.rs",
  "crates/nocentraldb/src/sync/session.rs",
  "crates/nocentraldb/src/sync/session/person_keys.rs",
  "crates/nocentraldb/src/sync/wire.rs",
  "crates/nocentraldb/src/sync/wire/person_keys.rs",
];

/** Whether `path` is on the list. */
export const reserved = (path) =>
  KEY_AND_CRYPTO.some((entry) =>
    entry.endsWith("/") ? path.startsWith(entry) : path === entry,
  );

/**
 * Files of the core crates, the relay server or the Rust SDK that the test's
 * marker matches but that only draw public ids, nonces or jitter, read a
 * public key as an id, re-export, or are text tables whose messages hold a
 * marker's word, each with what it does.
 */
export const CRYPTO_EXCEPTIONS = {
  "crates/ncdb-core/src/ids.rs":
    "draws random object, space and change ids from the secure generator; an id is public, not a secret",
  "crates/ncdb-core/src/model_lock/mod.rs":
    "draws a random model id from the secure generator; a model id is public, not a secret",
  "crates/ncdb-core/src/rich_text/anchor/mod.rs":
    "draws a random read version for the anchor cache; it names a cached reading, not a secret",
  "crates/nocentraldb/src/admission.rs":
    "reads the account's public recovery key as its identity, to show it in hex; it holds no secret",
  "crates/nocentraldb/src/lib.rs":
    "re-exports the SDK's types, RecoveryCode among them; the files that define them are on the list",
  "crates/ncdb-relay-aws/src/item.rs":
    "draws random jitter for a retry's pause; it spreads contending writes, not a secret",
  "crates/ncdb-relay-lambda/src/harness/mod.rs":
    "draws a connection id, a public id",
  "crates/nocentraldb/src/sync/merge.rs":
    "draws a random delay before a rotation; the delay spreads members apart, not a secret",
  "crates/nocentraldb/src/bridge/start.rs":
    "draws a random first number for the bridge's handles, cursors and later answers; a handle is public, not a secret",
  "crates/nocentraldb/src/sync/run.rs":
    "draws a random fraction for a retry's backoff; it spreads reconnects, not a secret",
  "crates/ncdb-core/src/texts/change.rs":
    "a text table; a marker's word appears in a message, no code here handles a key",
  "crates/ncdb-core/src/texts/view.rs":
    "a text table; a marker's word appears in a message, no code here handles a key",
  "crates/nocentraldb/src/texts/error/shard_0.rs":
    "a text table; a marker's word appears in a message, no code here handles a key",
  "crates/nocentraldb/src/texts/error/shard_1.rs":
    "a text table; a marker's word appears in a message, no code here handles a key",
  "crates/nocentraldb/src/texts/notice.rs":
    "a text table; a marker's word appears in a message, no code here handles a key",
};
