# 2026-12-29 · NOC-1063 · The cursor of a live query's page reads on after a handover when the page is unchanged

- Decided by: pm, following the owner's approval in NOC-1063
- Why: after a handover, every subscription is read again on the new owner, and a page that differs only in its cursor is not delivered again, so that a listener that reads does not take a hidden tab's database over again and again (2026-12-29-NOC-1063-a-hidden-tab-s-core-waits-2-s-before-it-connects.md). The listener keeps its page and that page's cursor, which then names the new owner's handle and reads on from there: the same query, the same items and the same next page mean the same position. A cursor from a one-time `find` still fails with `cursorOfAnotherModel`. No public name changes.
- Instead of: delivering every page with a cursor again after a handover, which kept the loop going for every list longer than its page; and keeping the page while its cursor fails, which leaves the app a cursor it cannot use.
- Topics: rfc-0006, browser, queries, tabs
