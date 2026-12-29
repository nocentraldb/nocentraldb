# 2026-12-29 · NOC-1063 · A hidden tab's core waits 2 s before it connects, for a call it makes and for a database it opens

- Decided by: Carsten, 2026-12-29, NOC-1063: "Ich stimme der Empfehlung zu."
- Why: a hidden tab gives the database up (NOC-332), so each call it makes takes the database over in a new core; that core connected to the relay at once, and the tab cut the connection when it gave the database up again after the call, often before the hello, about once a second with no pause. A wait of 2 s lets a tab that only answers its calls give the database up before it connects; a tab that keeps the database, such as for a waiting pairing, connects after the wait, and at once when its page is shown. Its writes are kept and go up when a tab next holds the database. The same holds for a database a page opens while hidden.
- Instead of: connecting at once, as before; holding the sync until the page is shown, which would leave a pairing or another call that keeps a hidden tab's database without its connection; and a backoff that outlives the worker, which keeps state across workers for a case nobody has seen.
- Topics: rfc-0006, browser, sync, tabs
