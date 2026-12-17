# 2026-12-12 · NOC-925 · Pairing an agent adds it to the spaces chosen for it, in the same call

- Decided by: Carsten, 2026-12-12, by approving the target picture of NOC-925 (case 3, step 3: "The same device pairs the agent and adds it to the chosen spaces, in one step.")
- Why: giving an agent access took two steps, pairing it and then adding it per space with `members.add` from its invitation, carried a second time. The device that pairs the agent already holds its invitation and signs its certificate, so it writes the agent's membership entries and key envelopes in the chosen spaces in the same call, before it returns the answer, as it does for a device. The agent still never holds the account key and never joins a space by itself: each add is an admin's, and a space nobody chose stays closed to it. With no spaces chosen it joins none, as before. An add that fails stops the pairing partway, and pairing again adds the rest (NOC-907).
- Instead of: keeping pairing and adding as two steps; pairing an agent into every space the pairing device administers, as a device is, which gives it more than its task needs.
- Topics: rfc-0010, rfc-0009, rfc-0019, accounts, pairing, membership
