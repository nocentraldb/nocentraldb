# 2026-11-30 · NOC-528 · An ad-hoc space takes an expiry date at creation, after which its members and the relay delete it

- Decided by: Carsten, 2026-11-30, on NOC-528, comment 87b7850b ("Ja, Option 1"): option 1 as the ticket states it. After the date, each member drops its copy and its keys, and the relay drops the log. It builds on NOC-416's deletion of a synced space; a member offline past the date keeps its copy until it comes back, which is to be stated plainly; the expiry is metadata visible to the relay.
- Why: the ticket's recommendation: it serves the purpose GENESIS gives ad-hoc spaces and makes data minimisation the default rather than the app's chore.
- Instead of: no expiry, the app deleting the space when the task ends (option 2), where deletion depends on the app and a crashed agent leaves the space behind; expiry on the member side only (option 3), where the relay keeps ciphertext it can never read past its use.
- Topics: rfc-0014, spaces, deletion, ad-hoc-spaces
