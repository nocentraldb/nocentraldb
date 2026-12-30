---
type: fix
tickets: [NOC-1076]
introduced: 0.1.0
components: [core, sdk-ts]
---
## Symptom
In a browser, a page read after a cursor that the app got before another tab took the database over could start at the wrong place, with no error: after a page of 10, it read objects 3 to 12 instead of 11 to 20, objects the app had already shown.

## When
An app with more than one tab of the same database, or with a tab that was hidden, that keeps the cursor of a one-time `find` across a takeover and pages on with it after the new owner gave a page of the same index.

## Cause
Each core numbered the cursors it gave the page from 1, so the cursor the app held named a cursor of the new owner's core, at another position of the same index.

## Fix
Each core numbers its cursors from a random start, as it does for its file handles, so a cursor from before a takeover names nothing in the new core and fails with `cursorOfAnotherModel`, as RFC 0006 says. The cursor of a live query's page still reads on from the new owner.

The same holds for the other numbers a core gives the page. A pairing call with a request handle from before the takeover is refused, and an answer to a relay or admission ask from before it is ignored.
