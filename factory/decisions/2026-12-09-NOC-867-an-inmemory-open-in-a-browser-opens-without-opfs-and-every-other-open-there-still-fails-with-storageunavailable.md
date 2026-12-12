# 2026-12-09 · NOC-867 · An `inMemory` open in a browser opens without OPFS too, and every other open there still fails with `storageUnavailable`

- Decided by: Carsten, 2026-12-09, on NOC-867, Q2 ("Ich stimme den Empfehlungen zu", https://linear.app/nocentraldb/issue/NOC-867#comment-65dedb3b)
- Why: NOC-347 refused `nc.open` where OPFS is missing because an app that wanted a lasting database silently got one that dies with its tab. An app that asks for `inMemory` asks for exactly that and gets `durability` `"temporary"`, so nothing is lost that it expected to keep. It opens in a private window of Firefox or WebKit as well. Every open without `inMemory` keeps the NOC-347 refusal with `storageUnavailable`.
- Instead of: refusing an `inMemory` open where OPFS is missing, as every other open is refused.
- Topics: rfc-0009, rfc-0006, sdk-ts, browser, opfs
