# 2026-12-13 · NOC-929 · An agent paired into chosen spaces is paired through any channel the person trusts

- Decided by: Carsten, 2026-12-13, NOC-929
- Why: an agent receives no account key, so its pairing keeps the channels it has today. RFC 0010 says plainly that an agent whose invitation was swapped on the way reads the chosen spaces' whole history at once, the same risk the invitation copied for `members.add` always carried; the mailbox's `accept` already makes the person type two words.
- Instead of: requiring a scan or the full fingerprint, as for a device, when an agent is paired with spaces.
- Topics: rfc-0009, rfc-0010, rfc-0019
