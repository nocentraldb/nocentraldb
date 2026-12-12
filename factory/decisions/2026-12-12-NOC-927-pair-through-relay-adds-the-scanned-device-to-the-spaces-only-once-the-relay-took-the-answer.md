# 2026-12-12 · NOC-927 · `pairThroughRelay` adds the scanned device to the spaces only once the relay took the answer

- Decided by: pm, 2026-12-12, on NOC-927; the owner reviews it in the PR
- Why: A code scanned by mistake made a stranger's device a member of every space the account administers. Sending the answer first lets the relay's existing check, that the member waits for this account, stop that, with no new message.
- Instead of: adding first and sending after (NOC-733), which keeps the stranger's device in the spaces; asking the relay first with a new message, which changes the wire format and still leaves a member added when the wait lapses in between.
- Topics: sdk, pairing, rfc-0019, rfc-0010
