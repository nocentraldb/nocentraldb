# 2026-12-09 · NOC-867 · The browser SDK opens a throwaway database with `nc.open({ inMemory: true })`, as Node.js does

- Decided by: Carsten, 2026-12-09, on NOC-867 ("Ich stimme den Empfehlungen zu", https://linear.app/nocentraldb/issue/NOC-867#comment-65dedb3b), after the ticket recommended the name and the behaviour below
- Why: RFC 0009 says "Both SDKs name the same options the same way", and Node.js already names this option `inMemory`, so a test reads the same in both. In a browser, `inMemory: true` opens a database with no OPFS, no name and no tab lock, so several are open at once; `inMemory` together with `name` is refused with `invalidValue`; `db.durability` reports `"temporary"`, as Node's `inMemory` does. RFC 0006 so reports `storage: "temporary"` in a browser for such a database, and RFC 0009 "Public names" lists `inMemory` for Node.js and the browser.
- Instead of: a browser-only name such as `temporary: true`, which would say the same thing under a second name.
- Topics: rfc-0009, rfc-0006, sdk-ts, browser, api, durability
