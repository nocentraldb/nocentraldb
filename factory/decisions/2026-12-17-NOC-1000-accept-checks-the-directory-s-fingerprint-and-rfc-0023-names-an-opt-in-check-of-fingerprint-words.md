# 2026-12-17 · NOC-1000 · `accept` checks the directory's fingerprint for now, and RFC 0023 and its API name an opt-in check of fingerprint words from the start

- Decided by: Carsten, 2026-12-17, NOC-1000 (C), in chat with pm
- Why: the directory stays the check for now (B). RFC 0023 and its API name the fingerprint-word check (A) from the start, so an app can switch it on later with no format change. In that check the person, besides the directory, checks a few of the invited account's fingerprint words, read through any channel they trust, before the invited account becomes a member. Until an app switches it on, the owner's condition holds only while the app's backend is honest.
- Instead of: the fingerprint-word check from the start for every app (A); keeping Q7 A with no word check named (B).
- Topics: rfc-0023, invitations, membership, public-api, privacy
