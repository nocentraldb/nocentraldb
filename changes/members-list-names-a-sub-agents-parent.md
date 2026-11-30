---
type: feature
tickets: [NOC-684]
components: [sdk-rust, sdk-ts]
---
## Problem
`members.list()` said that a member is a sub-agent, but not which agent started it, although the sub-agent's certificate names the agent that signed it. An app that shows its agents and their sub-agents together had to keep that link in its own records.

## Use
A sub-agent's entry carries `parent`: the member id of the agent that signed its certificate. Devices and agents have none.

```ts
for (const member of await space.members.list()) {
  if (member.parent !== undefined) showUnder(member.parent, member.id);
}
```

```rust
for member in space.members().list().await? {
    if let Some(agent) = member.parent {
        show_under(agent, member.id);
    }
}
```

`MemberInfo` is `#[non_exhaustive]`, so the new field breaks no app.
