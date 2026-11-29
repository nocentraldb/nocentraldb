---
type: fix
tickets: [NOC-653]
introduced: cycle
components: [core, sdk-rust, sdk-ts]
---
## Symptom

A new device's first sync of a space with long rich-text documents spent most of its time folding: each change to a rich-text field read, decoded, encoded and wrote the field's whole state again. A first sync of 10,000 changes typed into one document took 42.0 s natively and 83.0 s in a Chromium tab.

## When

When a device receives many changes to the same rich-text field, above all in a first sync, which receives them in pages of about 50.

## Cause

The view loaded the field's state from its stored bytes for every change and wrote it back after every change, though the state grows with every operation the document ever saw (1.2 MB at 10,000 operations).

## Fix

Within a receive, the view keeps the decoded state and its Yrs document of up to two rich-text fields between folds, and writes each field's bytes once when the transaction ends. It drops what it kept when the transaction rolls back, when the person keys change, when a rebuild steps, when a field's state is cleared or dropped, and before a receive whenever the database changed since the last receive committed. The same first sync of one document now takes 18.1 s natively and 67.2 s in a Chromium tab; with six documents of 1,700 changes, 10,000 changes take 10.1 s instead of 12.9 s natively and 100,000 take 129.5 s instead of 153.1 s. A kept field takes about 3.2 MB at 10,000 operations. The bytes written are the same as before; nothing on disk or on the wire changes.
