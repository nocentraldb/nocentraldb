---

type: feature
tickets: [NOC-606, NOC-608, NOC-609]
components: [core, sdk-rust, sdk-ts]
---

## Problem

Rich text was in no release: `space.richText` answered `notSupported`, and `@nocentraldb/tiptap` was not on npm.

## Use

`@nocentraldb/sdk` now holds rich text, and `@nocentraldb/tiptap` is published with it, so `space.richText` opens a binding that `ncEditor` builds a TipTap editor on. As hardening, until a dependency update, only members of the account that created a space write its rich text. A member of another account reads the field, its binding reports `{ status: "readOnly", reason: "richTextOtherAccount" }`, and its rich-text writes, anchored edits, first documents, and moves or copies of a written rich-text field into a space of another creating account are refused with `richTextOtherAccount` (`ErrorCode::RichTextOtherAccount` in Rust). A linked per-database account counts as another account. An update such a member writes outside the SDK is parked on every copy, counted in `space.status` under `richTextOtherAccount`, and folds once the rule is lifted.
