# RFCs

NoCentralDB is designed in the open. Each RFC here describes one part of the design. It says at its top whether it is a draft or decided, and it states the current design as one complete text. Its "History" is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc NNNN` lists each decision that changed RFC NNNN, by date, with its file.

| RFC | Title |
| --- | --- |
| [0001](0001-nocentraldb.md) | NoCentralDB: the whole design on a few pages. Start here. |
| [0002](0002-change-and-log-format.md) | The change and the log format |
| [0003](0003-keys-and-cryptography.md) | Keys and cryptography |
| [0004](0004-merge-rules-basic-types.md) | Merge rules for basic values, sets and links |
| [0005](0005-schema-and-model-lock.md) | The schema language and `model.lock.json` |
| [0006](0006-local-view.md) | The local view on SQLite, natively and in the browser |
| [0007](0007-relay.md) | The relay protocol and its AWS backend |
| [0008](0008-membership.md) | Membership, roles and the first change of a space |
| [0009](0009-sdk-api.md) | The SDK API for apps |
| [0010](0010-accounts.md) | Accounts: the account key, the recovery code, adding and linking devices |
| [0011](0011-plugin-field-types.md) | Plugin field types: how a field type is written, registered and loaded |
| [0012](0012-multi-tab-browser-storage.md) | Several tabs on one browser database, without one owning tab |
| [0013](0013-rich-text.md) | Rich text as a field type: Yjs updates in a change, TipTap, anchored edits |
| [0014](0014-deleting-a-space.md) | Deleting a space, a space that expires, and every space of an account (draft) |
| [0015](0015-relay-admission.md) | Who may create spaces on a relay, without a redeploy |
| [0016](0016-moving-an-object.md) | Moving an object to another space, so a single note can be shared |
| [0017](0017-mcp-server.md) | The ncdb MCP server: an agent's own member, serving the tools an app declares |
| [0018](0018-model-api-for-placement.md) | The model API for an app that decides placement: named indexes, one reference type, edges, indexes through a reference |
| [0019](0019-pairing-through-the-relay.md) | Pairing a device through the relay: an account's pairing mailbox, and the fingerprint as words |
| [0020](0020-tauri.md) | Tauri apps: the core runs natively in the app's Rust process, and the page reaches it through a plugin |
| [0022](0022-files-and-images.md) | Files and images, as a field type and as embeds in rich text |

## Giving feedback

Feedback on any RFC goes to GitHub Discussions, category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback).

- **Reply in the RFC's own discussion.** It is named after the RFC, such as [RFC 0001: NoCentralDB](https://github.com/nocentraldb/nocentraldb/discussions/21). Keep to one topic per reply, so that each point gets its own thread of answers.
- **Start a new discussion** in the category when your point needs room of its own. The form asks which RFC and section you mean, your situation, and where the design would break for you.
- **Open a pull request** against the RFC's file to change its text: a typo, an unclear sentence, a wrong link.

Tell us about your app, your situation and where the design would break for you: reports of problems help us more than feature requests. The [FAQ](../faq.md) may already answer your question. Security problems never go into a discussion: see [SECURITY.md](../../.github/SECURITY.md).

A decided RFC still takes feedback. Its decisions change only through a decided change to its text, so a point against one takes longer, and the answer may be that we keep the decision and say why.

## How a decided RFC changes

A newly published RFC states its design directly. Each choice sits in the section it belongs to: what was chosen, a sentence on why, and the options not taken where a reader would ask "why not X?". There is no list of decisions, and there are no references such as "decision S13".

A decided RFC changes by rewriting its text, never by adding to it. A pull request that changes a decided RFC does four things:

1. The change is written into the text where it belongs, so that the RFC reads as if it had been written that way from the start. The pull request adds no amendment section and no mark such as "(Amendment 3)": an RFC has no amendment sections.
2. The decision goes under "Decisions", in short form: when, what changed, and a link to its entry in the decision log ([`factory/decisions/`](../../factory/decisions/)). The entry names nobody who decided: the decision log's entry says who decided, why, and which options were not taken. Where a decision was made on its ticket and has no entry yet, the line names the ticket. This section appears only once a decision is made after publication, on new findings.
3. The pull request adds the decision's file to the decision log with the RFC's topic, `rfc-NNNN`, which puts it into the RFC's "History". A change that decides nothing, such as a typo, a link or a wording that says the same, gets no History entry: the pull request's body says why instead, in a line `RFC-change: <reason>`. The `changes` check holds a pull request that changes an RFC and does neither ([`scripts/check-rfc-history.mjs`](../../scripts/check-rfc-history.mjs)).
4. The RFC's sidecar names what decided each of its statements, as [The sidecar](#the-sidecar) says. An RFC that has no sidecar yet gets one for the sections the change touches, not for its whole text; the sidecar grows section by section as the RFC changes.

"History" is generated from the decision log: one entry for each decision whose topics name the RFC, with its date and its file, a superseded decision marked as such. The RFC's own "History" section holds only the line that points to it, so two pull requests that change one RFC never edit the same line. The git log keeps how the drafts got there. A change to a decision waits for the owner, as every RFC decision does. A withdrawn decision stays under "Decisions", marked as withdrawn.

## The sidecar

The RFC's text names no decision by its id. What decided each statement stands next to it, in a sidecar file: `NNNN.refs.md` beside the RFC `NNNN-<title>.md`. A new RFC comes with its sidecar, and so does every change to a decided RFC; an RFC that has not changed since 2026-11-30 gets its sidecar when it next changes, for the sections that change touches. Until the owner decides whether the older RFCs get the rest of theirs (NOC-708), a sidecar may cover only part of its RFC.

The sidecar holds one line for each statement that decides something a developer, another member, the relay or the disk can observe: a name, a format, a limit, a behaviour, a refusal, a guarantee or its limits. Explanation, examples and the reasons why need no line, and neither do the lines of "Decisions", which name their source already, or the "History" section, which is generated. Each line stands under the heading of the RFC section its statement is in, quotes the statement, and names what decided it:

```markdown
# References of RFC 0020

## Keys, pairing and recovery

- "No key reaches the page, the WebView's storage or the IPC." → GENESIS "The SDK manages keys so developers never handle one."; RFC 0003 "<words of RFC 0003>"

## The security boundary

- "The plugin refuses `open` from a page that is not of the app's own origin, whatever the capability says." → decision 2026-11-29-NOC-669-the-tauri-plugin-needs-the-permission-nocentraldb-default-and-accepts-only-pages-of-the-app-s-own-origin.md
```

- **The first line** is `# References of RFC NNNN`. Prose may follow before the first section; after it, every line is a heading, a reference line or blank.
- **A section** is `## ` and a heading of the RFC, at any level, written as the RFC writes it. Text before the RFC's first `##` heading stands under its title.
- **A reference line** is `- "<quote>" → <reference>; <reference>`. The quote is the statement's own words, as short as names it: it stands exactly once in its section, line breaks counting as spaces.
- **A reference** is one of four: `decision <file>`, a file of the decision log that no later decision supersedes; `ticket <id>`, a ticket in which the owner decided, or was asked to decide, the statement; `GENESIS "<quote>"`, words of `factory/GENESIS.md`; or `RFC NNNN "<quote>"`, words of another RFC.

The gate checks the form: each section is a heading of the RFC, each quote still stands in its section, each decision file exists and is current, each ticket id has the tracker's form, and each GENESIS or RFC quote still stands there (`node scripts/rfc-refs.mjs --check`). It does not reach the tracker, so whether a cited ticket exists, and whether a reference covers its statement, is the design reviewer's to check ([`factory/roles/design-reviewer.md`](../../factory/roles/design-reviewer.md)). The reviewer, a session that did not write the RFC, quotes each reference's own words next to its statement and finds it covered, partly covered or not covered; a statement with no line is a finding too. The RFC goes to the owner once every statement has a reference that covers it.

## What happens to your feedback

We read every reply and answer within a week. Each point ends in one of four ways, and the answer in the discussion says which:

1. **A change to the RFC's text.** The change is written into the RFC as [How a decided RFC changes](#how-a-decided-rfc-changes) says, and its pull request links back to the discussion. A change to a decision waits for the owner, as every RFC decision does.
2. **A ticket.** Work the point asks for, outside the RFC's text, becomes a ticket in the project's tracker. The tracker is not public, so the reply says when the work ships.
3. **An answer in the FAQ.** A question the RFC already answers, but not clearly enough, becomes a FAQ entry.
4. **No change, with the reason.** The design keeps what it says, and the reply explains why.

When an RFC's next draft or a change to its text is merged, its discussion gets a short summary of what changed and which replies led to it. Watch the repository's releases, or the discussion itself, to hear about it.
