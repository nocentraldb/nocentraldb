---

title: Copies and convergence
description: A full copy on every member, and the same state on all of them.
sidebar: { order: 3 }
---

Every member keeps the complete encrypted log of each space it belongs to and **folds** it, that is, applies each change in turn, into a local SQLite view. Reads are local; they never wait for the network.

Writes **converge**: the same set of changes yields the same state on every member, in any order of arrival. Each field type says how concurrent edits merge. A change that loses to one its author had not seen stays identifiable as such, the same way on every member.

In **island mode**, with no relay at all, members keep working. When the network is gone, your writes are stored locally, and they sync when the relay is back.

In the browser, the copy lives in the origin private file system (OPFS), and the browser may delete it when storage runs low. `db.durability` reports what is at risk: [Browser apps and durability](/docs/browser-durability/) says what each browser keeps.

## How a change flows

One write on one member, from the moment the app calls `write` to the same state on every member:

1. **The write.** The member encrypts the change with the space's content key, signs it with its member key, and folds it into its own view at once: the write resolves before the relay has it. A write above the relay's limit of 16 MiB becomes several changes, split between objects.
2. **The push.** The SDK sends the change to the relay in the background. While the relay cannot be reached, the change waits in the local log and goes once the relay is back; `db.sync.current()` counts the changes the relay has not confirmed yet.
3. **The relay.** It checks the signature and that the author may write, appends the change to the space's log and hands it out from a cursor. It holds no keys, so it cannot read the change.
4. **The other members.** Each one receives the change, checks the signature and that the author was a member, decrypts it and folds it into its own view. A member that is offline gets it when it reconnects.
5. **The merge.** Where two members changed the same thing concurrently, the field type's merge rule decides, the same way on every member, in any order of arrival.

![One change from Bob's phone to Alice's laptop through the relay, in eight steps. The phone encrypts the change with Project A's content key, signs it with its member key, and folds it into its own view. The relay checks the signature and that the author may write, and appends the change to Project A's log. The laptop checks the signature and that the author was a member when it wrote the change, decrypts it and folds it.](/diagrams/0001-one-change.svg)

[How NoCentralDB works](/docs/how-it-works/) follows the same change on its example, and [RFC 0002, the change and the log](https://github.com/nocentraldb/nocentraldb/blob/main/docs/rfc/0002-change-and-log-format.md) defines it.
