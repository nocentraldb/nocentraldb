# 2026-12-08 · NOC-393 · `space.history(collection, id, options)` pages the changes that wrote an object, each with its author, time, action and fields, in RFC 0004's order

- Decided by: proposed by the coding agent (NOC-393); the owner decides with the review of the RFC's pull request
- Why: an app shows what happened to an object and by whom, the same on every member. Each `HistoryEntry` holds `change`, `author`, `at` (the change's clock, the author's claim), `action` (`"create"`, `"update"`, `"delete"`, `"restore"`) and `fields`, the names of the fields it wrote. It is ordered by clock, author member id and change id, as RFC 0004's stamp order does with the change id for the operation id, so a change comes after every change it saw; `order` is `"newest"` by default or `"oldest"`, which gives who created the object. Pages follow a query's `take` (50, at most 1000) and `after`. An object with no change in the copy gives an empty page.
- Instead of: `$author` or `$createdBy` on every read object, which cannot name who changed an object many members wrote; one history across all spaces on `db`, which has no order every member shares.
- Topics: rfc-0009, sdk-api, public-api
