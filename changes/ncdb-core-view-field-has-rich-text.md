---
type: breaking
tickets: [NOC-640, NOC-628]
components: [core]
---
## Problem
`ncdb-core` from crates.io was built without rich text, so its `view::Field` and `view::FieldState` had no rich-text variant, and an embedder of the core could not see a rich-text field in the view's model.

## Use
Every build of `ncdb-core` now holds rich text, so `view::Field::RichText` and `view::FieldState::RichText` are part of its public API, as in the npm package's core. `model.field("notes", "body")` returns `Some(Field::RichText(_))` for a rich-text field instead of `None`.

## Migration
A `match` on `ncdb_core::view::Field` or `ncdb_core::view::FieldState` needs an arm for `RichText`, or a wildcard arm. Apps that use the Rust SDK, `nocentraldb`, change nothing.
