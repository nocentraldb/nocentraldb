---
type: feature
tickets: [NOC-940, NOC-943]
components: [sdk-rust]
---
## Problem

A Rust app on an older `model.lock.json` could not see an option a newer version of the app added to a choice: the choice read as unset, and a set of choices left the option out, although the database keeps the option as written.

## Use

Read the choice as a `Choice`, and a set of choices as a `Vec<Choice>`:

```rust
use nocentraldb::Choice;

match task.get::<Choice>("status")? {
    Some(Choice::Known(status)) => show(&status),
    Some(Choice::Unknown(raw)) => show_as_written(&raw),
    None => {}
}
let labels: Option<Vec<Choice>> = task.get("labels")?;
```

A read as `&str` or as `&[Value]` works as before: the choice reads as unset, and the set leaves the option out. A personal choice field still reads as unset (NOC-945).
