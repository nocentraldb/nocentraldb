---
type: breaking
tickets: [NOC-1004]
components: [sdk-rust, sdk-ts]
---
## Problem
Giving an agent access took two steps: pairing it, then adding it to each space with `members.add` from its invitation, carried to an admin a second time.

## Use
The device that pairs the agent adds it to the spaces you name, each with a role, in the same call, and returns one `agentAdded` notice per space:

```ts
const { added } = await db.account.pairThroughRelay({
  kind: "agent",
  invitation,
  spaces: [{ space: project.id }, { space: notes.id, role: "reader" }],
});
```

A role left out makes the agent a writer. `db.account.pair` and the mailbox's `accept(answers, { spaces })` take the same option. In Rust, `Account::pair_agent(&invitation, &[(space, Role::Writer)])`, `Account::pair_agent_through_relay` and `IncomingPairing::accept_agent(answers, &spaces)`. Every space must be one this device holds and administers, or the pairing is refused with `notAllowed` or `invalidValue` before anything is added or answered; a device's pairing that names spaces fails with `invalidValue`.

## Migration
No code needs to change: every call that compiled before still compiles and does the same. The API report lists the change as breaking because `IncomingPairing.accept` gained the optional second parameter `options`, which changes the line that declares it.
