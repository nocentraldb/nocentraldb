# GOALS.md — what the factory works towards

This file lists every goal the owner set for this factory. For each goal it gives what the goal is, when it was set, the decision it comes from, and when it counts as reached. It holds no status and no assessment: those go in pm's daily note, whose first section is a table over these goals (`factory/roles/pm.md`, "The daily note").

Only the owner sets, changes or drops a goal. pm adds one here only from a recorded owner decision, and asks the owner in a needs-owner ticket when a goal is unclear or has no date.

The consumers are named in the tracker, not here. "The first consumer" is the app whose launch comes first. "The coordination tool" is the second consumer, a tool through which agents coordinate work. "The third consumer" is an app built on the coordination tool.

## The order (2026-11-29)

The first consumer's launch comes first, then the coordination tool's migration to NoCentralDB, then the third consumer. On desktop the order is macOS, then Windows, then Linux.

- **Set:** 2026-11-29, by the owner.
- **Decision:** [`2026-11-29-no-ticket-the-current-goal-is-the-first-consumers-launch-then-the-nexus-flow-migration-then-manufakt-io.md`](decisions/2026-11-29-no-ticket-the-current-goal-is-the-first-consumers-launch-then-the-nexus-flow-migration-then-manufakt-io.md)
- **Reached when:** the first consumer runs in production on NoCentralDB for its launch. For that, nothing is lost, it is fast enough in real use, and it runs where the consumer runs.

## The seven goals (2026-12-01)

The goal above all seven is to support the consumers. All seven come from one decision: [`2026-12-01-no-ticket-the-factory-works-towards-seven-goals-that-support-its-consumers.md`](decisions/2026-12-01-no-ticket-the-factory-works-towards-seven-goals-that-support-its-consumers.md). None has a date yet. pm asked the owner for dates and for the open points marked below (NOC-756).

### G1. The first consumer works in the browser and on a second kind of device, and work syncs

A user works on both, and their work syncs between them.

- **Set:** 2026-12-01.
- **Reached when:** the consumer's app runs on NoCentralDB in the browser and on the second kind of device. The same user works on both, and every change reaches the other one. *Open (NOC-756): the owner wrote "in the browser and on the web". pm reads the second kind as the desktop app.*

### G2. All relevant data of a personal CRM, images included, can be imported into the first consumer

- **Set:** 2026-12-01.
- **Reached when:** an import moves every relevant record and image of the personal CRM into the first consumer's app on NoCentralDB. A failed import leaves nothing behind. *Open (NOC-756): which data counts as relevant.*

### G3. Agents can be used in the first consumer

Agents can work on its data, also in a context of their own, on another machine or in the cloud.

- **Set:** 2026-12-01.
- **Reached when:** an agent on another machine or in the cloud reads and writes the first consumer's data through NoCentralDB. It sees only the spaces it was given.

### G4. The coordination tool migrates fully to NoCentralDB

It gives up none of its first version's features, except the one the owner excluded.

- **Set:** 2026-12-01.
- **Reached when:** the coordination tool runs on NoCentralDB, and every feature of its first version but the excluded one works there.

### G5. Agents coordinate their work through the coordination tool

In effect, the factory moves from its tracker and its manual steps to the coordination tool.

- **Set:** 2026-12-01.
- **Reached when:** this factory's pm and coding agents (cloud sessions) take their tickets from the coordination tool and report through it. The factory no longer uses its current tracker.

### G6. The third consumer moves to the coordination tool's second version, on NoCentralDB

- **Set:** 2026-12-01.
- **Reached when:** the third consumer runs on the coordination tool's second version, which runs on NoCentralDB.

### G7. Our own process is optimised: the factory, CI and the decision log

- **Set:** 2026-12-01.
- **Reached when:** *open (NOC-756).* pm proposes measuring it with the daily note's section "How automatic the chain runs": fewer approvals and questions for the owner per merged PR, nothing he does by hand, and no incidents.
