# GOALS.md — what the factory works towards

This file lists every goal the owner set for this factory. For each goal it gives what the goal is, when it was set, the decision it comes from, and when it counts as reached. It holds no status and no assessment beyond whether a goal is reached: those go in pm's daily note, whose first section is a table over these goals (`factory/roles/pm.md`, "The daily note").

Only the owner sets, changes or drops a goal. pm adds one here only from a recorded owner decision, and asks the owner in a needs-owner ticket when a goal is unclear.

The consumers are NexusFlow's own products, as GENESIS names them (owner, 2026-12-02, NOC-756). nexflow.it is the first consumer: the app whose launch comes first. nexus-flow is the second, a tool through which agents coordinate work. manufakt.io is the third, an app built on nexus-flow.

## Dated goals (2026-12-19)

The seven goals below carry no dates of their own; the consumers set the dates (owner, 2026-12-02, NOC-756). The dates the owner has set so far are these. The consumers' own milestones, which the factory serves, are in the next section.

- **Originals of stored files on every device** (NoCentralDB, serving nexflow.it's milestone Z10): by 2027-01-08. Reached when the original of a stored file, not only its preview, reaches every device of the account: the core (NOC-851), the relay (NOC-852) and the SDKs. Set by the owner on 2026-12-17, in chat with pm: "Ja, und wir wollen, dass das bis 8.1.2027 geliefert ist".
- **G3, agents can be used in nexflow.it:** by 2027-01-08. Set by the owner on 2026-12-19, in a comment on pm's daily note: "Bitte auf den 8.1.27 legen".
- **Pairing a device is simple and documented** (NoCentralDB, serving manufakt.io's G8): by 2027-01-20. Reached when, for each trap a developer met while pairing (NOC-1030), the method removes it or a developer guide documents it well enough that a developer builds pairing without asking; scanning a code and typing two words are equal ways in, and a phone can scan a code that a desktop shows in either direction (NOC-1037). The owner, relayed by manufakt.io's pm on 2026-12-23: "Insgesamt stelle ich fest, dass das Koppeln echt tricky und kompliziert ist. Hier muss bei NoCentralDB entweder das Verfahren oder die Dokumentation deutlich besser werden, damit andere Entwickler nicht auf die gleichen Probleme stoßen." Set as a goal here by the owner on 2026-12-23, on the coordinator's queue: "Ja".

## The consumers' milestones the factory serves (2026-12-19)

The consumers set these goals in their own repositories, and each one's GOALS.md holds the binding wording. This list repeats only the name, the product and the date, as the coordinator's board showed them on 2026-12-19, so that pm can name on every owner card the goal a ticket serves. The list is ordered by date.

| Date | Goal | Product |
|---|---|---|
| 2026-12-22 | G4, setting up sync in one guided flow (`nxs sync`) | nexus-flow, with manufakt.io's connect page |
| 2026-12-22 | G2, manufakt.io on nexus-flow's second version | manufakt.io |
| 2026-12-30 | Z3, meetings in the desktop app | nexflow.it |
| 2026-12-31 | G5, more devices join the account | manufakt.io (nexus-flow G6) |
| 2026-12-31 | G7, app-foundations removed | manufakt.io |
| 2027-01-03 | G2, the factory runs fully on nxs | nexus-flow |
| 2027-01-04 | G3, manufakt.io shows what nexus-flow's second version can do | manufakt.io |
| 2027-01-14 | G5, short-lived access for coders only through their pm | nexus-flow |
| 2027-01-18 | G1, the NoCentralDB relay for every space, in production with alarms and backup | manufakt.io |
| 2027-01-20 | G4, the factory runs on nexus-flow instead of its tracker | manufakt.io |
| 2027-01-20 | G8, pairing a device is simple and well documented | manufakt.io |
| 2027-03-31 | G6, public boards | manufakt.io (nexus-flow G7) |

## Reached: the watch-bundestag chain (2026-12-14)

This was the goal above every other from 2026-12-14 until it was reached. The repository watch-bundestag becomes the test environment of the new chain, checked by the morning of 2026-12-15 at the latest. Its workspace migrates to the new nexus-flow version and syncs through manufakt.io's staging chain. A Claude Code cloud environment syncs against that relay, and the factory of nexus-flow builds the app watch-bundestag with it. Requests from the manufakt.io and nexus-flow pm sessions that serve this goal come first. Every owner card names the goal it serves, this one above all.

- **Set:** 2026-12-14, by the owner.
- **Decision:** [`2026-12-14-no-ticket-the-top-goal-is-the-watch-bundestag-chain-on-the-new-nexus-flow.md`](decisions/2026-12-14-no-ticket-the-top-goal-is-the-watch-bundestag-chain-on-the-new-nexus-flow.md)
- **Reached when:** the owner has checked the chain: the workspace runs on the new nexus-flow version, syncs through manufakt.io's staging relay, and a cloud environment syncs against it while the nexus-flow factory builds watch-bundestag.
- **Reached:** 2026-12-19. The owner, in a comment on pm's daily note of 2026-12-19: "Das Ziel darfst du als erledigt festhalten."

## The order (2026-11-29)

nexflow.it's launch comes first, then nexus-flow's migration to NoCentralDB, then manufakt.io. On desktop the order is macOS, then Windows, then Linux.

- **Set:** 2026-11-29, by the owner.
- **Decision:** [`2026-11-29-no-ticket-the-current-goal-is-the-first-consumers-launch-then-the-nexus-flow-migration-then-manufakt-io.md`](decisions/2026-11-29-no-ticket-the-current-goal-is-the-first-consumers-launch-then-the-nexus-flow-migration-then-manufakt-io.md)
- **Reached when:** nexflow.it runs in production on NoCentralDB for its launch. For that, nothing is lost, it is fast enough in real use, and it runs where nexflow.it runs.

## The seven goals (2026-12-01)

The goal above all seven is to support the consumers. All seven come from one decision: [`2026-12-01-no-ticket-the-factory-works-towards-seven-goals-that-support-its-consumers.md`](decisions/2026-12-01-no-ticket-the-factory-works-towards-seven-goals-that-support-its-consumers.md). The goals carry no target dates. The consumers set the dates; the order of the goals only says how much weight each one gets (owner, 2026-12-02, NOC-756).

### G1. nexflow.it works in the browser and in the desktop app, and work syncs

A user works on both, and their work syncs between them.

- **Set:** 2026-12-01.
- **Reached when:** nexflow.it runs on NoCentralDB in the browser and in the desktop app. The same user works on both, and every change reaches the other one. The owner's "im Browser und im Web" means the browser and the desktop app (NOC-756).

### G2. All relevant data of a personal CRM, images included, can be imported into nexflow.it

- **Set:** 2026-12-01.
- **Reached when:** an import moves every relevant record and image of the personal CRM into nexflow.it on NoCentralDB. A failed import leaves nothing behind. Which data counts as relevant is nexflow.it's to say, in its dialogue with the owner, and it still moves (NOC-756).

### G3. Agents can be used in nexflow.it

Agents can work on its data, also in a context of their own, on another machine or in the cloud.

- **Set:** 2026-12-01.
- **Reached when:** an agent on another machine or in the cloud reads and writes nexflow.it's data through NoCentralDB. It sees only the spaces it was given.
- **Due:** 2027-01-08. The owner, in a comment on pm's daily note of 2026-12-19: "Bitte auf den 8.1.27 legen".

### G4. nexus-flow migrates fully to NoCentralDB

It gives up none of its first version's features, except the one the owner excluded.

- **Set:** 2026-12-01.
- **Reached when:** nexus-flow runs on NoCentralDB, and every feature of its first version but the excluded one works there.

### G5. Agents coordinate their work through nexus-flow

In effect, the factory moves from its tracker and its manual steps to nexus-flow.

- **Set:** 2026-12-01.
- **Reached when:** this factory's pm and coding agents (cloud sessions) take their tickets from nexus-flow and report through it. The factory no longer uses its current tracker.

### G6. manufakt.io moves to nexus-flow's second version, on NoCentralDB

- **Set:** 2026-12-01.
- **Reached when:** manufakt.io runs on nexus-flow's second version, which runs on NoCentralDB.

### G7. Our own process is optimised: the factory, CI and the decision log

- **Set:** 2026-12-01.
- **Reached when:** the daily note's section "How automatic the chain runs" shows it: the owner's approvals and questions per merged PR keep falling, nothing is done by hand, and there are no incidents for a week (owner, 2026-12-02, NOC-756).
