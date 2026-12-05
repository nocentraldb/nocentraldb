---
type: fix
tickets: [NOC-735]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom
The notice `erased` said "other devices and agents of this account erase only when they run the erasure too". A developer read it as: every other device of the account has to notice the erasure and run it itself.

## When
On every call that erases a person (`db.erase` in Rust, its TypeScript counterpart), in the notice's text.

## Cause
The sentence was meant for spaces this database does not hold, but it named devices instead. In a space that two devices hold, the shred reaches every member through the log, and each member deletes its copy of the key.

## Fix
The notice now says "spaces this database does not hold, such as those of other apps or agents of this account, are erased only when the erasure runs there too." RFC 0009 quotes the new text. The notice code and what the call does are unchanged.
