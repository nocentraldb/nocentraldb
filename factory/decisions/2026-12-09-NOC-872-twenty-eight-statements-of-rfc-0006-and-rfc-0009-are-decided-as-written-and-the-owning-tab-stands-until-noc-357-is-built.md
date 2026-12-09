# 2026-12-09 · NOC-872 · Twenty-eight statements of RFC 0006 and RFC 0009 that no decision stated are decided as written, and the owning tab stands until NOC-357 is built

- Decided by: Carsten, 2026-12-09, on NOC-872 ("OK", https://linear.app/nocentraldb/issue/NOC-872#comment-e9f0711d), after the ticket held all 28 statements with the recommendation "decided as written"
- Why: the design review of #697 (NOC-810), which gave these sections full sidecar lines as NOC-712 requires, found statements in older RFC text that rest on no decision. Each describes what the shipped SDK does. They are decided as the RFCs state them:
  1. RFC 0009 "Open and close": "`nc.open` resolves before a rebuild ends";
  2. the Node.js option names `path`, `keyFile`, `inMemory` and `agent`, the options of the Rust SDK;
  3. `invalidValue` when neither `path` nor `inMemory` is given;
  4. `invalidValue` for another name;
  5. "`nc.open` does not fail because one space belongs to another model";
  6. "an error that names both model ids";
  7. the value `best-effort`;
  8. "The SDK adds no rule of its own; a `ws://` URL the browser refuses leaves the database offline.";
  9. RFC 0006 "What the SDK reports": "at most once per fold or push";
  10. "It does not promise that the copy survives the user clearing site data …";
  11. "and whenever the page becomes visible again";
  12. "before it creates a key";
  13. "A record that cannot be read or written leaves the open as it was";
  14. RFC 0009 "Open and close": "with the same type and options";
  15. "Every write that resolved is already committed, so closing loses nothing";
  16. RFC 0006 "The browser": "Each database reserves two slots in the pool, for its file and its rollback journal";
  17. "`opfs-sahpool` needs no `SharedArrayBuffer`, so the app's site does not need the COOP and COEP headers.";
  18. "An eviction takes the view, the log and the member key together.";
  19. the owning tab: the owning-tab behaviour RFC 0006 describes stands as the shipped SDK's behaviour until RFC 0012's design (NOC-357) is built. It covers every statement RFC 0006 makes about the owning tab: one owner per Web Lock `nocentraldb/<name>`, the other tabs over a `BroadcastChannel`, the hand-over on close and on hide, declined calls going to the next owner, the second lock `nocentraldb/<name>/worker`, waiting while a phone freezes the owner, the new owner's reopen, and `cursorOfAnotherModel` after a hand-over. NOC-177, NOC-333 and NOC-352, superseded by NOC-357, are not cited for it; NOC-748 keeps only the `storageFailed` sentence;
  20. "the app talks to it through the SDK's asynchronous API, which is the same API it uses natively";
  21. RFC 0006 "What the SDK reports": "A Chromium private window reports `best-effort`";
  22. `ifStorageLost` defaults to `"refuse"`;
  23. on `waitingForTab`: "This tab's calls, writes included, wait; none fails.";
  24. "A waiting write is not counted in `unconfirmed`: it is not written yet, and it is lost if the user closes the tab before it runs.";
  25. "Outside a browser it is always false";
  26. "A tab whose own `nc.open` runs while the owner is frozen waits in `nc.open`";
  27. "An edit that waits in the outbox is not counted in `unconfirmed`";
  28. "Where a browser deletes the origin's data as a whole, at eviction or when the user clears it, the record goes with the files and the key, and the next open is a first one".
- Instead of: deciding each statement on a ticket of its own.
- Topics: rfc-0006, rfc-0009, sdk-ts, browser, opfs, durability
