# 2026-12-19 · NOC-1005 · The mailbox's accept answers first and adds the new device only once the relay took the answer

- Decided by: Carsten, 2026-12-19, on NOC-1005: "D"
- Why: option D of NOC-1005: "`accept` answers first and adds after the relay took the answer. This is the order the one-scan way already follows since NOC-927. If the relay refuses the answer, the device declines and adds nothing. No format change. Both ways to pair then follow the same order, including NOC-927's retry of a failed add. It changes two decided sentences: RFC 0019, "A request without a scan", step 8: "On accept, the device runs RFC 0010's pairing as `db.account.pair` does …". RFC 0010, "Pairing the same member again": "answering first and adding afterwards" was not taken for `pair`. The mailbox's `accept` moves to the one-scan way's order. `db.account.pair` with two codes stays as it is."
- Instead of: option A of NOC-1005, the relay's replay of a challenged request carrying its positions to the challenger, a format change in the relay, both backends and the SDKs, with `accept` keeping its order.
- Topics: rfc-0019, rfc-0010, pairing
