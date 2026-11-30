# 2026-11-29 · NOC-654 · A space being joined is listed with `joining: true` and no model, in both SDKs, and Rust's `SpaceInfo` is `#[non_exhaustive]`

- Decided by: Carsten
- Why: NOC-637 D lists a space being joined in `db.spaces` and reports it as joining. The entry carries `joining: boolean` / `joining: bool` and `model: null` / `model: Option<SpaceModel>` while it joins, since the genesis seals its `model.id` and the copy cannot open it yet; every other entry carries `joining: false` and its model. `db.spaces.get` answers `notFound` for it until it opens, with no new error code. `SpaceInfo` becomes `#[non_exhaustive]`, so the next field added to it breaks no Rust app; an app reads its fields and never builds one. Built in NOC-659.
- Instead of: `model: "joining"` / `SpaceModel::Joining`, which mixes a state into the model; a separate state field with an enum of its own, which adds a type for one state; a new error code on `db.spaces.get`.
- What this does not do: an account space that a newly paired device is still joining cannot be told from an app space before it opens, since its genesis seals the shipped model's id too, so it is listed as joining until it opens and then leaves the list. A space whose member was removed before it ever opened stays listed as joining, with no role.
- Topics: sdk, sdk-rust, sdk-ts, rfc-0009, breaking
- Supersedes: 2026-11-10-NOC-151-list-shows-a-space-once-its-model-id-opens.md
