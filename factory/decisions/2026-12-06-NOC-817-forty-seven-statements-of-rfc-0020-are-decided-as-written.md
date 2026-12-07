# 2026-12-06 · NOC-817 · Forty-seven statements of RFC 0020 that no decision stated are decided as written

- Decided by: Carsten, 2026-12-06, on NOC-817 (option 1, "Ich stimme allen Empfehlungen zu", https://linear.app/nocentraldb/issue/NOC-817#comment-25396aed)
- Why: the design review of RFC 0020's sidecar (NOC-707, #668) found statements that rest on no decision. Most describe what the Tauri plugin built in NOC-672, NOC-673 and NOC-674 already does. They are decided as RFC 0020 states them:
  1. Summary: in the page, `nc.open` takes what it takes in a browser: model, lock, relay, name, pairing, recover, admission, warnings;
  2. Summary: one Tauri channel per session carries the answers and the events in the order the core sends them;
  3. Summary: the test app runs with each platform's keystore;
  4. "The packages": the subpath uses `@tauri-apps/api` for `invoke` and `Channel`, as an optional, exactly pinned entry in `peerDependencies`;
  5. "In the page": `nc.open` with `core: tauri()` does what RFC 0009 "Open and close" lists, in that order, with the core in the app's process;
  6. "In the page": the model is checked against the lock in the page, before the plugin is called, as in a browser;
  7. "In the page": the options are the browser's, with the same meaning: `model`, `lock`, `relay` (a URL or a function), `name`, `pairing`, `recover`, `admission` and `warnings`;
  8. "What the page may not choose": the page never names `inMemory` or `agent`;
  9. "What the page may not choose": the member is a device; an agent runs the Rust SDK or the MCP server;
  10. "One database per name": a session with a relay function gets the relay asks while it is the first session that gave one; when it ends, the next such session gets them;
  11. "One database per name": each session sees the others' writes through its fold events at once;
  12. "A session per page": a session ends when its page calls `db.close()`, and when its window is destroyed;
  13. "A session per page": the plugin then does what `db.close()` does for that session alone: it gives back the session's rich-text leases with their clocks, drops its cursors, stops following its spaces' status, and declines its open relay and admission asks;
  14. "A session per page": a call the session already sent is answered first, so a write that left the page is committed even when the page is gone;
  15. "A session per page": hiding a window, minimising it or switching to another app ends nothing; the core keeps syncing while every window is hidden, for as long as the app runs;
  16. "What no longer applies from the browser": `waitingForTab` never appears in `db.durability`;
  17. "What no longer applies from the browser": a session outlives its page being hidden, and the rich-text binding never opens its lease again under a new core;
  18. "Keys, pairing and recovery": in a Tauri app, `keyStoreUnavailable`'s text names the missing Secret Service, not a key file;
  19. "Calls, events and subscriptions over Tauri's IPC": the plugin's commands work on raw bytes, so no request or answer is turned into JSON;
  20. `open` takes the bridge's `open` request and a Tauri `Channel`;
  21. `open` starts the session, opens or joins the database, and answers the session's handle;
  22. `call` takes one bridge request and the session's handle, in a request header; it returns at once, and the answer comes through the session's channel;
  23. one channel per session keeps the order of answers and events exactly;
  24. a session's calls are answered one at a time, in the order sent;
  25. two sessions' calls run side by side on the shared database;
  26. every event of the bridge reaches the session it concerns;
  27. each session has a fold feed of its own on the database;
  28. `subscribe`, `db.sync.current()` and `space.status` work in the page as in a browser;
  29. Tauri's global events, `emit` and `listen`, were not taken;
  30. "Rich text": a lease belongs to the session, so a reload gives it back with its clock, and the next page leases again;
  31. "Rich text": once a write's request has left the page, the core commits it, whatever happens to the page;
  32. "Rich text": an app that handles the close itself, such as one that hides its window to the tray, keeps doing so; the plugin waits only when the window really closes;
  33. "Rich text" and "What this does not do": a crash or a kill of the app's process loses the edit of the last pause, the typing of the last 2 s;
  34. "The security boundary": the plugin's README shows a capability that grants it to the app's main window only;
  35. content crosses the IPC in plaintext, inside the app's own process and its WebView; it reaches no network and no file;
  36. the plugin logs no request, answer or event;
  37. a logger the app adds to Tauri's IPC would see content, and the README says so;
  38. a window cannot be limited to some spaces;
  39. "Testing on Linux, macOS and Windows": Rust tests build the plugin into `tauri::test::mock_builder()` and call its commands as a page would;
  40. they cover the sessions, the shared database, the refusals, the version check and a session's end;
  41. the test app's page runs the SDK's tests through `core: tauri()`, with the cases RFC 0020 lists;
  42. the test app runs against each platform's real keystore;
  43. one test runs Linux without a Secret Service and expects `keyStoreUnavailable`;
  44. the CI workflow also runs on `main`;
  45. "What this does not do": it does not protect content from code running in the app's process or a granted page, nor the keystore entry from other processes of the same user on Windows, or of the same session on Linux;
  46. "The security boundary": every page that can call the plugin reads and writes every database of the app, with every space its member belongs to;
  47. out of scope: Electron and other WebView hosts, which could host the same bridge in the same way.
- Instead of: deciding them except named points, each named point getting its own ticket (option 2).
- Topics: rfc-0020, tauri, sessions, security, rich-text
