# 2026-12-13 · NOC-967 · A pairing on AWS costs nothing while nobody pairs besides one read per ping

- Decided by: pm, on NOC-967
- Why: the AWS relay closes a lapsed request for its followers after a follower's ping (NOC-965), and to know whether a pinging connection follows a mailbox it reads `connections` once per ping, for every connection; at RFC 0007's cost example that is about $0.06 a month, and a follower then hears `"lapsed"` within about 5 minutes with no format change.
- Instead of: keeping the follow on the connection's own item, which saves the read but changes the AWS table format; or an EventBridge schedule each minute, which changes the AWS stack and scans the whole `pairing` table every minute, also while nobody pairs.
- Topics: relay, pairing, aws, rfc-0007, rfc-0019
