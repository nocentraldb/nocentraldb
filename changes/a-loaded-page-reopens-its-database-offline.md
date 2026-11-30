---
type: fix
tickets: [NOC-698]
introduced: 0.1.0
components: [sdk-ts]
---
## Symptom
In Safari and other WebKit browsers, `nc.open` failed after a few milliseconds when a loaded page opened a database again while it had no network, after it had closed it, so the page could not reach its own local data.

## When
A page that is already loaded closes a database (or a tab gives it up and takes it again) and opens it again while offline. A first open on a cold page with no network still needs the app's own offline shell, such as a service worker.

## Cause
Every open started a new Worker from the SDK's worker script, and WebKit does not take that script from its cache without network, even within the same page.

## Fix
The page keeps the worker a closed database gave back and opens the next database in it, so a reopen fetches nothing. A worker whose core failed still ends, and the next open starts a new one; so does a reopen after the browser dropped the database's files, which then needs the network as before.
