# 2026-11-29 · NOC-648 · A hidden tab runs its hide hooks first and gives the database up once their calls are answered

- Decided by: coding agent (NOC-648), on pm's direction
- Why: the tab's hide handler ran before the rich-text binding's own and stopped the worker at once, so the binding's write waited for a next worker that a reloaded or navigated page never starts. The tabs layer now calls internal hide hooks (`Core.onHide`) before it gives the database up, keeps taking calls until they are answered, and gives it up then unless the page was shown again; with no hook it gives the database up at once, as before. Anything the page must write as it hides goes through a hook, not a `visibilitychange` listener of its own. A closed tab ends its worker before such a write commits, which stays open on NOC-651.
- Instead of: a listener of the binding's own, which runs after the hand-over; or giving the database up later than the hide handler for every page, which RFC 0006 rules out for a page with nothing to write.
- Topics: rich-text, browser, tabs, rfc-0006
