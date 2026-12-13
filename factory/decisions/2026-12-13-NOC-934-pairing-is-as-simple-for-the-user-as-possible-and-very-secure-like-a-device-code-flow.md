# 2026-12-13 · NOC-934 · Pairing is as simple for the user as possible and very secure, like a device-code flow

- Decided by: Carsten, 2026-12-13, through the coordinator's queue (NOC-934, RFC 0019)
- Why: "The details don't really matter to me. What matters to me: 1. for the user it is an uncomplicated experience. It should be as simple as at all possible for them. 2. It must be very secure. Take Touch ID or Face ID on the iPhone as the example. It makes the iPhone very secure, but handling it is very easy. With some services (e.g. AWS) one service gives me a link and a device code. When I click the link, I sign in to the other service and then confirm that the device code matches, and then the first service has access to the second. It must become that simple." pm decides the details of pairing by these two guidelines; only a point that weighs one against the other goes to the owner.
- Instead of: the owner deciding each detail of pairing.
- Topics: rfc-0019, pairing, usability, security, factory
