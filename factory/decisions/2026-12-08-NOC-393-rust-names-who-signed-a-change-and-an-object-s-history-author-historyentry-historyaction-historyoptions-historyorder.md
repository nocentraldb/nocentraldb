# 2026-12-08 · NOC-393 · Rust names who signed a change and an object's history `Space::author`, `Space::history`, `Author`, `HistoryEntry`, `HistoryAction`, `HistoryOptions` and `HistoryOrder`

- Decided by: proposed by the coding agent (NOC-393); the owner decides with the review of the RFC's pull request
- Why: the TypeScript names in snake case. `Space::author(&ChangeId) -> Result<Option<Author>, Error>`; `Space::history(collection, id, HistoryOptions) -> Result<Page<HistoryEntry>, Error>`; `Author { id, account: Fingerprint, kind: MemberKind, parent: Option<MemberId>, current }`, `HistoryEntry { change, author, at: Timestamp, action, fields: Vec<String> }`, `HistoryAction::{Create, Update, Delete, Restore}` and `HistoryOrder::{Newest, Oldest}`, all `#[non_exhaustive]`; `HistoryOptions { take, after, order }` a plain struct with `Default` (50, from the start, `HistoryOrder::Newest`), as `DeleteDatabase` is.
- Instead of: `Action`, a name too wide for the crate's root; a builder on the history call.
- Topics: rfc-0009, sdk-api, public-api, rust
