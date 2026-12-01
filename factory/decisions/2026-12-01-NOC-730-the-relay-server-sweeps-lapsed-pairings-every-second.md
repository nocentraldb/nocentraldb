# 2026-12-01 · NOC-730 · The relay server sweeps lapsed pairing requests and waits every second, and tells the followers `pairing-closed` with `"lapsed"`

- Decided by: coding agent, NOC-730
- Why: RFC 0019 deletes a request once its 10 minutes are over, and tells the devices that follow its mailbox why it closed. The relay core reads a request past its until as gone at once. So the sweep only decides when the row is deleted and when the followers hear of it: at most a second late. `Server::with_sweep_every` changes the interval.
- Instead of: a timer per request, or deleting a lapsed request only when the mailbox is next read, which tells no follower.
- Topics: relay, pairing
