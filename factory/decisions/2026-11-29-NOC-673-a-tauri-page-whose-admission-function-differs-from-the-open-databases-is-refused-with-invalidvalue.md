# 2026-11-29 · NOC-673 · A Tauri page that gives an admission function where the open database has none, or the reverse, is refused with invalidValue

- Decided by: Carsten, 2026-11-29, on NOC-673 (Q2 A)
- Why: the database takes its admission function from the page that opened it. If a later page's function differed and were let in, it would be called never, or the first page's would answer for it, with nothing to tell the developer. Refusing the join the same way as a different relay keeps anything from being lost silently. The message names the database and says that every page that opens it gives an admission function, or none does.
- Instead of: letting the page join, where the admission asks go only to pages that gave a function and a later page's function may never be called (B).
- Topics: tauri, rfc-0020, errors, sessions, admission
