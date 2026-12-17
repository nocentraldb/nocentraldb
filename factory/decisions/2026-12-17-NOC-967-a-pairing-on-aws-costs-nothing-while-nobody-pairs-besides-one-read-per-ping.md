# 2026-12-17 · NOC-967 · A pairing on AWS costs nothing while nobody pairs besides one read per ping

- Decided by: Carsten, 2026-12-17, NOC-967
- Why: to know whether a pinging connection follows a mailbox, the AWS relay reads one item in `connections` per ping, so that a follower hears "lapsed" within about 5 minutes with no other call (NOC-965); that is one consistent read per ping, for every connection, also while nobody pairs, about $0.06 a month at RFC 0007's cost example, and it needs no format change.
- Instead of: storing the follow on the connection's own item, which the relay already reads per message, which changes the AWS table format; or an EventBridge schedule that sweeps every minute, which changes the AWS stack and scans the whole `pairing` table every minute, also while nobody pairs.
- Topics: relay, pairing, aws, rfc-0007, rfc-0019
