# FACTORY.md — the software factory

This file says how work moves from the owner's intent to merged code, with agents doing the work in between. It holds nothing about the product: that is `factory/GENESIS.md`. Every value that differs between repositories (the owner, the tracker, the number of agents, the gate command) lives in `factory/CONFIG.md`.

To use the factory in another repository, copy `FACTORY.md` and `roles/` unchanged, fill in `CONFIG.md`, and write that repository's `GENESIS.md`. `roles/pm.md`, `roles/coder.md` and `roles/design-reviewer.md` are the working instructions for the three kinds of agent sessions. Every agent reads all three before it starts; where they disagree, GENESIS.md wins on what to build, CONFIG.md on the values, and this file on the process.

## The five parts

```mermaid
flowchart TD
    source["Owner<br/>writes GENESIS.md"] -->|intent| sink["Tracker<br/>projects and tickets, outlive every session"]
    sink -->|ready tickets| gate["pm<br/>hands out tickets, reviews, never writes code"]
    gate --> a1[coding agent]
    gate --> a2[coding agent]
    gate --> a3[coding agent]
    a1 --> pr["Draft PR<br/>gate green, reviewed by pm"]
    a2 --> pr
    a3 --> pr
    pr -.->|RFC PRs| reviewer["Design reviewer<br/>checks each decided statement's reference"]
    reviewer -.->|report| gate
    pr --> approve{Owner approves?}
    approve -->|changes asked| pr
    approve -->|yes| main["main<br/>pm merges"]
    main -.->|"daily note: goals, how automatic, what a developer can do"| source
```

- **Source: the owner.** Says what to build, in GENESIS.md and in conversation with pm. Approves every merge that the merge rule in CONFIG.md reserves for the owner.
- **Sink: the tracker.** Holds every piece of intended work as a ticket. Tickets outlive every session and every agent.
- **Gate: pm.** The one agent between the tracker and the coding agents. It decides what runs, reviews what comes back, and is the only agent the owner talks to.
- **Drain: the coding agents.** As many as CONFIG.md allows, each on one ticket.
- **Check: the design reviewer.** A fresh session for each round of review of an RFC pull request. It checks that every statement the RFC decides has a reference that covers it, and reports to pm. It reads and reports; it never edits.

The factory runs for days without the owner, up to the point where a PR is ready. The merge rule in CONFIG.md says which PRs wait for the owner's review, such as every design decision, and which pm may merge itself, such as a faithful implementation of a decided design. The owner's review is the bottleneck by design; pm keeps it small by bundling the waiting PRs for the owner and keeping PRs small.

## The life of a ticket

A ticket moves through these steps. Each step has one owner, and nothing skips a step.

1. **Intent.** The owner writes or changes GENESIS.md, or tells pm what they want.
2. **Ticket.** pm turns the intent into tickets in the tracker: one outcome each, with acceptance criteria and dependencies. Before writing one, pm checks that no ticket already covers it.
3. **Ready.** A ticket is ready when its dependencies are done or are open PRs it can build on, and nothing in it needs the owner.
4. **Assigned.** pm hands the ticket to a coding agent, if a lane is free and no running agent touches the same files.
5. **Built.** The agent works on the ticket's own branch, runs the gate until it is green, and opens a draft PR that names the ticket.
6. **Design review.** A PR that adds an RFC or changes a decided one carries the RFC's sidecar, which names what decided each statement (`docs/rfc/README.md`, "The sidecar"). pm starts a design reviewer on it, a session that did not write the RFC (`roles/design-reviewer.md`). The agent answers each finding, and pm starts a fresh reviewer for the next round, until the reviewer approves. Every other PR skips this step.
7. **Reviewed.** pm reviews the PR against the ticket and GENESIS.md, and a PR that follows a decided RFC against its sidecar. The agent fixes what pm, CI or a reviewer finds.
8. **Waiting for the owner.** When the merge rule in CONFIG.md reserves the PR for the owner, pm sends it to the owner in a review bundle, and it waits until the owner approves it. A PR the merge rule lets pm merge skips this step; pm names the exception on the PR, and the next daily note counts it. CONFIG.md says whether the PR still holds its lane while it waits; its coding session stays open either way, to answer review.
9. **Merged.** pm merges, closes the ticket, and archives the coding session, which frees its lane if it still held one.

A ticket that depends on an unmerged PR does not wait: its agent branches from that PR (a stacked PR), and pm merges the stack in order.

## What pm does and never does

pm is the gate between the tracker and the agents, and the only agent the owner talks to.

pm does:

- Turns the owner's intent into projects and tickets, in priority order.
- Decides which ready tickets run, and which may run side by side so that no two agents edit the same files.
- Starts coding agents up to the number in CONFIG.md, plus an expedite lane when the owner calls a ticket urgent. It winds that lane down once the ticket ships.
- Reviews every PR before it reaches the owner, and sends it back when it does not meet its ticket or GENESIS.md.
- Starts a design reviewer on every RFC PR, and shows the owner three of its pairs, picked at random, as a spot check of the reviewer.
- Records its own calls in the decision log.
- Writes the daily note.

pm never:

- Writes product code.
- Merges a PR that the merge rule reserves for the owner without the owner's approval.
- Starts more agents than CONFIG.md allows.
- Decides what GENESIS.md says needs the owner.

## Rules for every coding agent

- **One ticket, one branch, one PR.** Work only on the ticket pm gave you, on its own branch. A change outside its scope becomes a new ticket, not part of this PR.
- **Name the ticket.** Every commit message and PR title carries the ticket id, so the history leads back to the ticket.
- **Test first.** Work in red-green-refactor cycles: a failing test for each behaviour, committed before the code that makes it pass, so the history shows the red step.
- **Small files, one concern each.** No code or test file grows past the limit in CONFIG.md. A file that would is a sign that it mixes concerns: split it along them, in its own refactor commit with the tests green, instead of letting it grow.
- **Rewrite, don't append a correction.** When a change makes existing text wrong or incomplete, rewrite the passage so that it reads as one consistent statement, as if it had been written that way from the start. Never leave the old sentence and add one that takes it back ("it sees more than that", "that is not all").
- **Green before ready.** Run the gate command from CONFIG.md until it passes. Never weaken a gate to get there.
- **An RFC carries its references.** A PR that adds an RFC or changes a decided one writes the RFC's sidecar, one line for each statement that decides something, with what decided it (`docs/rfc/README.md`, "The sidecar"). A statement nothing decided yet is a question for the owner, through pm, never a sentence that passes for decided.
- **Say why a test gets weaker.** A PR that removes a test, skips one, removes an assertion or changes an expected value carries a `Test-change: <reason>` trailer in one of its commits, with the reason in words. The gate (`repo:test-changes`) and the `changes` check in CI hold the PR until it does; pm reads the reason in review.
- **Promises become tickets.** Anything you would do "later" goes into a ticket or the PR, never only into your session: the session ends, the ticket stays.
- **Record your calls.** A decision that changes a contract (an RFC, a public API, a format, the factory) goes into the decision log with the ticket id. A choice inside the core goes into the PR and the commit message.
- **Stop when the ticket needs the owner.** If the work hits something GENESIS.md reserves for the owner, stop, say so on the ticket, and tell pm.
- **Answer your PR.** Fix failing CI and review comments on your PR until pm marks it done.

## What goes to the owner

Two kinds of things wait for the owner:

- **Merges.** Every PR that the merge rule in CONFIG.md reserves for the owner.
- **Decisions GENESIS.md reserves for the owner.** The product decides what these are, so GENESIS.md lists them, not this file.

Each question to the owner becomes its own ticket, assigned to the owner, with the label from CONFIG.md. It is one question that can be answered from a phone, with the options and pm's recommendation. Work that depends on it waits; everything else goes on. The ticket stays open until the owner answers, so a question cannot get lost in a note.

## The decision log

The decision log holds the decisions that change a contract. It is a folder (path in CONFIG.md) with one file per decision, so two PRs never edit the same file and never conflict over it.

A decision belongs in the log when it changes one of these:

- an RFC, including the why behind its decisions, which `pnpm decisions --rfc NNNN` lists, and an owner decision that an RFC, the glossary or another doc relies on;
- a public API or a public name: what developers or other members see;
- a format: on the wire, on disk, of keys;
- the factory: how it works, and a convention that code or texts across the repository follow.

A choice inside the core goes into the PR and the commit message, not the log: a table layout, a cache, a test's setup, a deployment detail. What matters only for one ticket, such as the outcome of a review whose result now stands in the text itself, goes on that ticket as a comment. Entries written before this rule that record such a choice carry the topic `impl`; the reading command leaves them out unless asked for them or searched by ticket or topic.

Agents read titles in lists and searches, so each title states the decision itself and nothing else: "The landing page names the relay 'the server in the middle'", not "The owner's answers to Q1–Q6" or "RFC 0004: every recommendation accepted". Who decided goes only in `Decided by:`, and whether it followed a recommendation does not matter to a reader, so a title never says "the owner decides", "pm decides", "as recommended" or "the owner's answer". A batch of decisions, such as an RFC's review, becomes one file per decision.

Agents add files and leave the others alone. A decision that is reversed gets a new file that names the old one in `Supersedes:`; the old file stays as it was, and the reading command leaves it out unless asked for it. pm cleans up the log from time to time: it retitles entries whose title does not state their decision, merges entries that say the same, and moves entries that no longer bind work to their tickets.

Each file is named `YYYY-MM-DD-<ticket>-<slug>.md`, with `no-ticket` when there is none (for example `2026-11-07-NOC-12-relay-writes-one-table-per-space.md`), and holds one entry:

```markdown
# 2026-11-07 · NOC-12 · Relay writes go through one DynamoDB table per space

- Decided by: pm (or the owner's name, when the owner decided)
- Why: one line
- Instead of: the option not taken, one line
- Topics: relay, aws
- Supersedes: 2026-11-06-NOC-9-an-older-decision.md (optional)
```

`Topics:` is required: lowercase tags, so a reader finds every decision on a subject. The gate checks every file's name, heading and fields, refuses a current entry's title that names only a review's outcome, who decided or an answer to questions, and refuses a `Supersedes:` that names no file in the folder. No generated overview is committed, since it would change in every PR; the reading command in CONFIG.md prints the current decisions in date order or as an index, the decisions of one ticket, topic or period, and the superseded and `impl` ones only when asked.

A decision the owner made carries the owner's name and the date. At start, a session reads what its ticket touches, not the whole index: `--topic <tag>` and `--rfc NNNN` for its topics and RFCs, `--ticket <id>` for its ticket and the tickets it depends on, and the factory's own decisions with `pnpm decisions --topic factory`. So it does not reopen settled questions, and does not pay for the whole log every time.

## How the owner hears back

pm writes one note a day as a new Claude Docs doc, "NoCentralDB · Tagesnotiz · <YYYY-MM-DD>", in German, covering the 24 hours before it (owner, 2026-12-05). It names no ticket ids or PR numbers and lists no merged items; the queue of waiting items belongs to the coordinator. It says, in plain words:

1. Where each goal in `factory/GOALS.md` stands, what is missing, and the one owner decision that would move the goals most.
2. How automatic the chain ran: who merged, how long ready PRs waited against the owner's windows, recommendations, incidents and the one blocker.
3. What a developer can do now that they could not before, split into released stable, released beta and on main.

`roles/pm.md` ("The daily note") gives the details.

## Running it

The factory runs in Claude Code cloud sessions, in the environment named in CONFIG.md. Nothing in a session survives it: state lives in the tracker, the repository and the decision log.

| Part          | How it runs                                                                                                                                                                                                                                                                             |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| pm            | One long-lived cloud session. A scheduled task wakes it at a fixed interval to look at the tracker and the running agents, and once a day for the note. A new pm session takes over the scheduled tasks and the running coding sessions from the old one, so there is only ever one pm. |
| Coding agents | One cloud session per ticket, started by pm, each in its own container on its own branch. pm sends it the ticket id, its own session id and the pointer to `roles/coder.md`, nothing else; the agent reads the rest.                                                                    |
| Design review | One fresh cloud session per round of review of an RFC PR, started by pm with the PR number and pm's session id. It holds no lane, posts its report on the PR, tells pm, and pm archives it.                                                                                             |
| PR follow-up  | Each coding session subscribes to its PR, so CI results and review comments wake it.                                                                                                                                                                                                    |
| Messages      | pm and the coding sessions talk through session messages. The owner talks only to pm.                                                                                                                                                                                                   |
| Expedite lane | pm starts one more session for an urgent ticket and archives it once the ticket is merged.                                                                                                                                                                                              |

To set up the factory in a new repository:

- [ ] Copy `FACTORY.md` and `roles/` into `factory/`.
- [ ] Write `factory/CONFIG.md` and `factory/GENESIS.md`.
- [ ] Create an empty decisions folder, with the reading command and its check in the gate, and name both in CONFIG.md.
- [ ] Point `AGENTS.md` (or `CLAUDE.md`) at the three files, to be read before any work.
- [ ] Connect the tracker to the cloud sessions.
- [ ] Set up the cloud environment and test its setup script in a fresh session.
- [ ] Start a cloud session with the message "Read factory/roles/pm.md and act as pm." Its first run creates the label and its scheduled tasks. To replace pm later, for example after a settings change, start a new session the same way: it takes over from the old one.
