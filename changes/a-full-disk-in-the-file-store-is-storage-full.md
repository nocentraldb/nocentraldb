---
type: fix
tickets: [NOC-853]
introduced: cycle
components: [sdk-rust]
---
## Symptom

An add, a load or a save of a stored file that ran out of disk space or quota failed with `storageFailed`, so an app could not tell a person that there was no space left.

## When

Whenever the disk or the quota filled up while the Rust SDK wrote a stored file: sealing an add, downloading a file, or saving one to disk.

## Cause

The SDK gave every failure of the file store's file system as `storageFailed`; only the database told a full disk apart.

## Fix

A write that the disk or the quota had no room for now fails with `storageFull`, as a full database does (RFC 0009).
