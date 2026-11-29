---
type: feature
tickets: [NOC-640, NOC-628]
components: [core, sdk-rust]
---
## Problem
The crates on crates.io had no rich text: a Rust app built from them parked a rich-text field as an unknown type, and the Rust SDK had no `RichText`, `RichTextEdit` or `read_rich_text`.

## Use
`nocentraldb` and `ncdb-core` now hold rich text in every build, as `@nocentraldb/sdk` does; no Cargo feature turns it on or off. Read a field with `object.get::<RichText>("body")`, write a first document with `RichText::from_markdown("...")`, and edit it as an agent with `RichTextEdit::at(reading.version()).replace("about it", "about the plan")` after `space.read_rich_text("tasks", task, "body")`. The same limit holds as in TypeScript: as hardening, until a dependency update, only members of the account that created a space write its rich text. A member of another account reads the field, and its rich-text writes, anchored edits, first documents, and moves or copies of a written rich-text field into a space of another creating account are refused with `ErrorCode::RichTextOtherAccount`. A linked per-database account counts as another account. An update such a member writes outside the SDK is parked on every copy, counted in `space.status()` under `ParkReason::RichTextOtherAccount`, and folds once the rule is lifted.
