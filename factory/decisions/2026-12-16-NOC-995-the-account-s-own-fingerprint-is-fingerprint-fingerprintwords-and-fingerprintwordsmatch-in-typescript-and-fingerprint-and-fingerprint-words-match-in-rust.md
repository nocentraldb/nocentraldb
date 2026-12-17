# 2026-12-16 · NOC-995 · The account's own fingerprint is `fingerprint`, `fingerprintWords` and `fingerprintWordsMatch` in TypeScript, and `fingerprint` and `fingerprint_words_match` in Rust

- Decided by: Carsten, 2026-12-16, NOC-995: "Option A"
- Why: option A of NOC-995 names the calls of NOC-994. TypeScript `db.account.fingerprint(): Promise<string | null>`, `db.account.fingerprintWords(): Promise<readonly string[] | null>` and `db.account.fingerprintWordsMatch(words: readonly { position: number; word: string }[]): Promise<boolean>`, beside `pairingFingerprint` and `pairingFingerprintWords` and with the `{ position, word }` answers of `confirmRecoveryCode`. Rust `Account::fingerprint() -> Option<Fingerprint>` and `Account::fingerprint_words_match(&[(usize, &str)]) -> Result<bool, Error>`.
- Instead of: option B, Rust `own_fingerprint()` and `check_fingerprint_words(...)`, and TypeScript one `fingerprint()` that gives `{ digits, words }` and `checkFingerprintWords(...)`.
- Topics: rfc-0009, rfc-0019, public-api, accounts, sdk
