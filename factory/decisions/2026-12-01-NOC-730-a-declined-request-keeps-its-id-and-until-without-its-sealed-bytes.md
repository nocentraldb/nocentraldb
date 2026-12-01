# 2026-12-01 · NOC-730 · A declined pairing request loses its sealed bytes at once, and its id, member and until stay until it lapses

- Decided by: Carsten, 2026-12-01, on NOC-738, as the coding agent proposed (NOC-730)
- Why: RFC 0019 says a decline deletes the request at once, and also that `pairing-status` answers `pairing-answer` once a request was declined. Deleting the sealed request and keeping only its id, poster and until does both: a device that reconnected learns that it was declined, not that it lapsed. A withdrawal deletes the whole row, and `pairing-status` then answers `unknown_request`, as the RFC says.
- Instead of: deleting the whole row on a decline, so that a device that reconnected would read the decline as a lapse.
- Topics: relay, pairing
