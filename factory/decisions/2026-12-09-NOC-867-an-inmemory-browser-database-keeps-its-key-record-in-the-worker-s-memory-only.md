# 2026-12-09 · NOC-867 · An `inMemory` browser database keeps its key record in the worker's memory only

- Decided by: Carsten, 2026-12-09, on NOC-867, Q3 ("Ich stimme den Empfehlungen zu", https://linear.app/nocentraldb/issue/NOC-867#comment-65dedb3b)
- Why: a throwaway database has nothing on OPFS, so its key record lives in the worker's memory with the database, and nothing is written to IndexedDB; both go when the database closes. A key record that outlived its database would be orphaned state in IndexedDB with no database to open it. This is how Node's `inMemory` behaves. RFC 0003 "The member key" keeps a browser database's key record in IndexedDB; RFC 0009 names this exception, and NOC-871 writes it into RFC 0003.
- Instead of: keeping the key record of an `inMemory` database in IndexedDB, as for a database on OPFS.
- Topics: rfc-0009, rfc-0006, rfc-0003, sdk-ts, browser, keys
