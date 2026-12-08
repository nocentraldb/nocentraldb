# 2026-12-08 · NOC-393 · `space.author(change)` names the member that signed a change, a removed member included

- Decided by: proposed by the coding agent (NOC-393); the owner decides with the review of the RFC's pull request
- Why: every change is already signed by its author's member key (RFC 0002), and compaction keeps every control change forever (RFC 0008), so the membership entry with the author's certificate stays in the log after a removal. `space.author` returns an `Author` with the names `members.list()` uses, `id`, `account`, `kind`, `parent`, and `current` for whether it is still a member; `undefined` (`None`) when the copy holds no change with that id whose signature it verified; `invalidValue` for a text that is no change id. An app reads who wrote a change instead of an author field it writes itself, which any writer could set to anyone (nexus-flow R6).
- Instead of: an author field the app writes; `members.list()` alone, which names only current members.
- Topics: rfc-0009, sdk-api, public-api, membership
