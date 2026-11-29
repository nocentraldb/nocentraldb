---
type: fix
tickets: [NOC-655, NOC-651]
introduced: cycle
components: [sdk-ts, core]
---
## Symptom

In the browser, a paragraph typed into an open rich-text editor less than 500 ms before its tab closed was lost in every browser, and before a reload or a navigation away in Firefox and Safari: it was missing when the field was opened again, and other devices never received it.

## When

When the page of an open `space.richText` binding goes away within the binding's pause in typing (500 ms, at most 2 s while typing goes on).

## Cause

The binding writes its unwritten edits as its page is hidden, but through the database's worker, and the browser ended the worker together with the page before that write was stored.

## Fix

As its page is hidden, the binding now also puts what the database has not answered into the page's `localStorage`, at once, and deletes it once the write is answered. The next `nc.open` of the database in that browser writes it before anything reads the field, and a tab of the app that stays open writes it as soon as the other page has gone. The waiting edit is plain text in the browser profile until then, which erasure does not reach. An edit that cannot be written, for example because the member may no longer write the space, is reported in `db.durability.current().droppedEdits`, without its text. A page that ends without a hide event, such as a crashed tab, still loses up to 2 s of typing.
