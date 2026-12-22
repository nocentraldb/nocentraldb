# 2026-12-20 · NOC-853 · A stored file with an empty name is written with no name, and its reference carries no key 5

- Decided by: pm, 2026-12-20, NOC-853, as pm's comment on NOC-853 of 2026-12-17, carried over from NOC-953 and posted under the owner's account, asked: "decide here whether the SDK writes no key 5 (name) in a stored file's reference when the app gives an empty name, and record it as a decision"
- Why: Key 5 is optional, and the core reads it as optional text either way (NOC-953). An empty name says nothing a missing one does not, so one form is enough: `space.files().add` with an empty name gives a file whose `name` is `None`, and a read of a reference that does carry an empty key 5, from another writer, reads it the same way. The reference stays as short as it can be.
- Instead of: writing key 5 with an empty text, which would give two forms of the same file.
- Topics: rfc-0022, files
