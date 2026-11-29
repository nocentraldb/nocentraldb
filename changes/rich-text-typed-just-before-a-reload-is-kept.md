---
type: fix
tickets: [NOC-648]
introduced: cycle
components: [sdk-ts]
---
## Symptom

In the browser, a paragraph typed into an open rich-text editor less than 500 ms before the page was reloaded or the browser navigated away was lost: it was missing when the field was opened again, and other devices never received it.

## When

When the page of an open `space.richText` binding goes away within the binding's pause in typing (500 ms, at most 2 s while typing goes on).

## Cause

The binding writes its unwritten edits as its page is hidden. But the tab that owns the database gives it up in the same moment, and its handler ran first: with nothing else in flight, it stopped its worker at once. The binding's write then waited for the next worker of the tab, which a page that goes away never starts.

## Fix

The tab now asks the bindings for their writes before it gives the database up, and stops its worker only once those writes are answered. A page shown again before then keeps the database.
