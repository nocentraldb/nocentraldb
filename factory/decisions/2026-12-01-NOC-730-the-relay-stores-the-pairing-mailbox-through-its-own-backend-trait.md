# 2026-12-01 · NOC-730 · The relay stores the pairing mailbox through its own backend trait, `PairingStore`, beside `RelayStore`

- Decided by: coding agent, NOC-730, agreed by pm; part of what the owner decides on NOC-738
- Why: The owner's decision is pending on NOC-738, which recommends this choice. The AWS backend gets the mailbox in NOC-731. A separate trait lets it compile and serve everything else until then, and its own conformance suite (`pairing_conformance_suite!`) runs only against a backend that implements it. Until NOC-731, the Lambda relay answers every pairing request with `unknown_mailbox`, which RFC 0019 defines for a relay that does not serve the account.
- Instead of: adding the calls to `RelayStore`, which would block this PR on the AWS backend or need stub methods there.
- Topics: relay, pairing, aws
