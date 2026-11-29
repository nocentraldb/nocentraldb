# 2026-11-28 · NOC-565 · An anchored edit is refused with `anchorNotFound`, `anchorAmbiguous`, `anchorInsideMarkup`, `versionExpired` or `editNotSupported`, and the lease cases are no public code

- Decided by: Carsten (2026-11-27, NOC-565, B)
- Why: an agent learns from the error: `anchorInsideMarkup`, a quote that occurs but whose end falls inside markup, tells it to quote the markup whole, where `anchorNotFound` would make it retry the same quote. `editNotSupported` stays apart from the existing `notSupported`. The two lease cases cannot happen through the SDK, so they stay internal; the SDKs answer them with `storageFailed`. Rust names them `AnchorNotFound`, `AnchorAmbiguous`, `AnchorInsideMarkup`, `VersionExpired` and `EditNotSupported`. The core's lookup refuses a quote that occurs in the version read, but nowhere with both ends on text, as `AnchorInsideMarkup`.
- Instead of: one `anchorNotFound` for every quote not placed on text (A).
- Topics: rich-text, rfc-0013, agents, errors, public-names
