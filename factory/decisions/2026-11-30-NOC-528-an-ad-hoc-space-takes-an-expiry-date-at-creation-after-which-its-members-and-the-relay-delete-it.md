# 2026-11-30 · NOC-528 · An ad-hoc space takes an expiry date at creation, after which its members and the relay delete it

- Decided by: Carsten, 2026-11-30, on NOC-528 (option 1)
- Why: an ad-hoc space gives a sub-agent only what its task needs, and once the task ends its data should go without anyone remembering to delete it, which data minimisation asks for too. It is built on the deletion of a synced space (NOC-416, RFC 0014), which is designed first. The RFC states plainly that a member offline past the date keeps its copy until it comes back, and that the expiry is metadata the relay sees. The public option name goes to the owner with that RFC.
- Instead of: no expiry, the app deleting the space when the task ends (option 2), where a crashed agent leaves the space behind; expiry on the members' side only, with the relay keeping the ciphertext (option 3), where the relay keeps data past its use.
- Topics: rfc-0014, spaces, deletion, ad-hoc-spaces
