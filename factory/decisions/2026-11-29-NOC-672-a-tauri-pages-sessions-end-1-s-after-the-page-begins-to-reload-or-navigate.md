# 2026-11-29 · NOC-672 · A Tauri page's sessions end 1 s after the page begins to reload or navigate

- Decided by: coding agent (NOC-672), a choice RFC 0020 leaves to the plugin
- Why: RFC 0020 ends a page's session when the page reloads or navigates, and answers first a call the session already sent. Tauri's page-load event can come before a request the old page sent on its way out, such as from `pagehide`, reaches the plugin. Ending the session at once would refuse that request. So the plugin ends the old page's sessions after the same 1 s hold as a window's close, and a session the next page opens meanwhile is not ended. In the test app on Linux, WebKitGTK sent no request from `pagehide` at all, so there the hold changes nothing. It covers a WebView that does send one. The cost is that a database whose last page reloaded stays open 1 s longer.
- Instead of: ending the sessions on the page-load event at once, which refuses a request still on its way.
- Topics: tauri, rfc-0020, sessions, durability
