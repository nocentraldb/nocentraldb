---
type: feature
tickets: [NOC-853]
components: [sdk-rust]
---
## Problem
A device that should hold a full copy of its spaces, such as an agent on a server, had to call `keep` for every stored file itself, and a file read from a field another member wrote it into could read damaged naming that member instead of the one who uploaded it.

## Use
`OpenOptions::files(FilePolicy::All)` keeps every stored file a database's spaces refer to: the Rust SDK loads each one beside the sync, with the limit and waits of `keep`, and loads a released file again. `FilePolicy::OnDemand` stays the default. `FileState::Damaged { author }` now names the member who wrote the file into the space, whichever field it was read from.
