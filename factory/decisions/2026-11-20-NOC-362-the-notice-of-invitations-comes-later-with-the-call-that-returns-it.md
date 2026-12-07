# 2026-11-20 · NOC-362 · The notice of invitations comes later, with the call that returns it

- Decided by: Carsten, 2026-11-20, on NOC-362
- Why: RFC 0003 says every permission change returns a notice in plain words, but no call that returns one for invitations is built yet; its notice comes with that call. The owner decided the same for the notice of moving data between spaces, which has since come with the move as `objectMoved` (NOC-447). Recorded as a decision file by NOC-709; RFC 0003, "How the SDK hides keys", carries it.
- Instead of: defining the notice's text now, before the call that returns it
- Topics: notices, invitations, rfc-0003
