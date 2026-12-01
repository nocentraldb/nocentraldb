# 2026-12-01 · NOC-726 · Four statements of RFC 0010 that no decision stated are decided as written

- Decided by: Carsten, 2026-12-01, on NOC-726 (option 1)
- Why: each statement either follows from an earlier choice (BIP-39 words, member certificates with the account-key statement) or describes what the code does since RFC 0010 was decided on 2026-11-10, and none had a decision of its own:
  1. the recovery code uses the BIP-39 English word list, with the 4-bit checksum BIP-39 fixes for 128 bits;
  2. a new device checks the pairing certificate against its own member id;
  3. other admins add a certified device of a known account without a fingerprint check, since the certificate and its statement prove the account;
  4. after losing the recovery code while a device remains, the person can still use the account, but nobody can make a new account key, so after a lost device the account can no longer be answered; the person makes a new account and links the old one into it.
- Instead of: deciding only some of them and opening a ticket for each one left out (option 2).
- Topics: rfc-0010, accounts, recovery, pairing
