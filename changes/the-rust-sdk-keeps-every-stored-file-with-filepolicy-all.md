---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
`OpenOptions::files(FilePolicy::All)` keeps every stored file a database's spaces refer to: the Rust SDK loads each one beside the sync, with the limit and waits of `keep`, and loads a released file again. `FilePolicy::OnDemand` stays the default. A file whose bytes do not open now names the member who wrote it into the space, whichever field it was read from.
