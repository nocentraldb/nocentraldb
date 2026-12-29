---
type: fix
tickets: [NOC-1063]
introduced: 0.1.0
components: [sdk-ts, core]
---
## Symptom
In a browser, a tab whose page was hidden opened a new connection to the relay about once a second, each closed within a second and most before the first message, with no pause between them. A tab hidden while it caught up stayed on "connecting" and fetched nothing, sometimes for many minutes. The relay's access log showed hundreds of empty connections from one tab.

## When
An app in a browser whose page is hidden, behind another tab or app, while it calls the database. Most often an app with a listener that reads the database each time it is called: of a live query (`db.subscribe`, `space.subscribe`), of `space.status`, or of `db.spaces`.

## Cause
A hidden page gives the database up, so each call it makes takes the database over in a new core, which connected to the relay at once and lost the connection when the page gave the database up again after the call. A takeover also called the listeners of live queries, `space.status`, `db.spaces`, `db.account.spaces()`, `db.sync`, `db.durability` and `db.view` again with what they already had, so a listener that read took the database over again, and so on.

## Fix
A core that a hidden page takes over, or opens, waits 2 s before it connects; a page that only answers its calls gives the database up before then and opens no connection, and one that keeps it, or is shown again, connects, at once when shown. Its writes are kept and counted in `unconfirmed`, and go up when a tab next holds the database. After a takeover, a listener is called only when what it gets differs from what it last got. A page that differs only in its cursor is not delivered again, and the cursor the app holds reads on from the new core. A provisional erasure that is only older is no change.
