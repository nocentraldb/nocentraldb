# 2026-12-13 · NOC-929 · A pairing retry that names another role for a space the agent is already a member of fails with alreadyMember

- Decided by: Carsten, 2026-12-13, NOC-929
- Why: the retry is refused with `alreadyMember` before anything is added, so a role never changes without a word; the app changes it with `members.setRole`.
- Instead of: counting the space as done with its old role; letting the retry set the new role.
- Topics: rfc-0009, rfc-0010, rfc-0019
