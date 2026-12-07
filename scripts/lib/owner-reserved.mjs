// Files the owner reviews by AI_POLICY: key handling and cryptography stay
// with the owner even when a pull request fits an exception (NOC-403).
// `.github/CODEOWNERS` owns each in a block of its own, and
// scripts/relay-deploy-workflow.test.mjs keeps that block equal to this
// list. An entry that ends in `/` is a directory.
export const KEY_AND_CRYPTO = [
  "crates/ncdb-core/src/keys.rs",
  "crates/ncdb-core/src/one_key.rs",
  "crates/ncdb-core/src/envelope.rs",
  "crates/ncdb-core/src/seal.rs",
  "crates/ncdb-core/src/mailbox/seal.rs",
  "crates/ncdb-core/src/pairing.rs",
  "crates/ncdb-core/src/personal.rs",
  "crates/ncdb-core/src/recovery.rs",
  "crates/ncdb-core/src/membership/genesis.rs",
  "crates/ncdb-core/src/membership/key_chain.rs",
  "crates/ncdb-core/src/membership/person_key.rs",
  "crates/ncdb-core/src/membership/person_key_wrap.rs",
  "crates/ncdb-relay/src/auth.rs",
  "crates/nocentraldb/src/keys/",
  "crates/nocentraldb/src/account/renew.rs",
];

export const CRYPTO_EXCEPTIONS = {};
export const reserved = (_path) => false;
