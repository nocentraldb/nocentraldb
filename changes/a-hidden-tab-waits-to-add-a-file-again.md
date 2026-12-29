---
type: fix
tickets: [NOC-853]
introduced: cycle
components: [sdk-ts]
---
## Symptom

A browser tab hidden while it added a large file with `space.files.add` could take the database back from the visible tab over and over, and `space.files.subscribe` called its listener again with the state it had already given after another tab took the database over.

## When

When another tab took the database over while a hidden tab added a `Blob` part by part; and for every followed file after a takeover.

## Cause

The addition began again in the new core at once, even in a hidden page, and each call it sent took the database back. The new core's answer to the subscribe went to every listener, changed or not.

## Fix

The addition begins again once the page is visible, as a keep that waits already does; if the database closes first, it ends with `closed`. A listener hears a file's state only when it differs from the last one it heard.
