# RFC 0014: Deleting a space, a space that expires, and every space of an account

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-416 · Draft

This RFC lets a space that synced be deleted: at the relay, on every member that comes back, and with its keys. It lets a space carry an expiry date from its creation, after which it is deleted the same way without anyone acting. And it lets an account delete every space it holds, which is what "delete my account" needs. Today a synced space cannot be deleted at all: RFC 0003 and RFC 0008 leave it to a later RFC, and neither SDK has a call for it ([The problem today](#the-problem-today)).

It builds on the roles, the sign-off and the provisional erasure of [RFC 0008](0008-membership.md) and the storage of [RFC 0007](0007-relay.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0014 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Draft, for the owner to decide. It adds two control entry types, a genesis key, a signed format and a relay error, which GENESIS.md reserves for the owner, and it drops a space's history, which principle 3 does not foresee ([Agreement with GENESIS.md](#agreement-with-genesismd)). The owner decided one part already: an ad-hoc space takes an expiry date at creation, after which its members and the relay drop it (2026-11-30, NOC-528). Every other choice names its options and a recommendation; [Questions for the owner](#questions-for-the-owner) lists them, Q1 to Q9. The text below describes the recommended answers.

**At 0.1.** Not built. No release has a call that deletes a synced space; the [follow-up tickets](#follow-up-tickets) build it once the owner decides.

**Out of scope.** Deleting a whole local database, which `nc.deleteDatabase` does for a closed database and which reaches no relay (NOC-531). Deleting a local ad-hoc space that never synced, which is a local deletion ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)). Deleting the archive of a compacted space, which the compaction RFC must define, since no archive exists yet. How long a relay keeps the log of a space nobody deleted (NOC-533). How a work order is claimed and validated, which the work-order RFC defines; this RFC only says who signs off a deletion.

## Summary

| Question | Answer |
| --- | --- |
| Who may delete a space? | An admin performs the deletion, and a second account that holds an admin member in the space signs it off, as for an erasure. In a space whose members all belong to one account, that account signs off its own deletion, which stays provisional for 7 days and can be taken back (Q1). |
| How does a deletion travel? | As a control change, the **space deletion** (entry type 9), with the sign-off in it. A **deletion take-back** (entry type 10) ends a provisional one. Both are signed and readable by the relay, like a shred entry. |
| When is it final? | A signed-off deletion is final when accepted: its verdict reads only its causal past, as a shred's does. A provisional one is final 7 days after the relay accepted it, unless the relay accepted a take-back first (Q2). |
| Can a space expire? | Yes. Its creator names an expiry date in the genesis. Once the date passes, the relay purges the space by its clock and each member deletes its copy by its own; no one writes a deletion. Which spaces may carry one (Q3), and whether the date can change (Q4), are the owner's. |
| What does each member's copy do? | Once it accepts a final deletion it could check, or its clock passes the expiry, a member deletes every row of the space, forgets its keys, overwrites the freed pages and keeps only a small record that the space was deleted. The app is told, with the count of its own changes the relay never confirmed. |
| What does the relay delete, and when? | Everything of the space: the log, the frames in S3, the generation graph, the person-key store, uploads and subscriptions. It stops serving the space at once, purges within a day, keeps the control changes for 90 days so returning members can check the deletion, and a tombstone of about 50 bytes for good, so no stale member brings the space back (Q5). |
| Is the space key crypto-shredded? | Not as a step of its own. A space key is stored only wrapped in key envelopes inside the log, so deleting the log deletes it (Q7). |
| How does it relate to erasure? | It uses erasure's sign-off and its provisional 7 days. It is wider: it removes non-personal content too, and with it the space's erasure audit. It does not erase a person in the spaces that stay. |
| What does deleting an account do? | It deletes every space whose members all belong to the account, the account space last, and leaves every space it shares with another account. Where the account holds the only admins of a shared space, it stops and asks the app to hand the role on or delete that space first (Q8). |
| What does it not reach? | Former members' copies, devices that never come back, members whose core is older or modified, the relay's backups for 35 days, exports, and objects moved or copied into other spaces. [What this does not do](#what-this-does-not-do) lists each. |

## The problem today

A space ends today in one of two ways, and neither removes its content:

- **Every member leaves**, or is removed. Each member that leaves keeps its copy ([RFC 0009, "Spaces"](0009-sdk-api.md#spaces)), and the relay keeps the log, the key envelopes and the person-key store, with no member left to read them.
- **Every object is deleted.** A delete is a tombstone that can be restored ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)): every earlier change stays in the log, readable by every member.

An erasure removes only personal fields, by destroying a person key ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). Non-personal content, such as a ticket's title or a note's body, has no key of its own to destroy.

Four needs wait on this, all from nexflow.it (NOC-416, NOC-528):

- **Delete my account.** The ciphertext at the relay must go, and the account's non-personal content with its spaces, without the app deleting items in DynamoDB and S3 around the relay.
- **Ad-hoc spaces that end.** When a sub-agent's task ends, the data in its ad-hoc space should go without anyone remembering to delete it. The owner decided that an ad-hoc space takes an expiry date at creation (2026-11-30, NOC-528).
- **Short-lived content.** Meeting transcripts that are really gone after a deadline. Many small spaces give fine-grained rights (GENESIS.md), so the app puts each transcript in a space of its own, and deleting or expiring that space makes it gone. A key per object or per collection, which would be a new key hierarchy in RFC 0003, is not needed for it.
- **Clearing a staging relay** of the spaces a test import wrote. Resetting the staging relay works today without this RFC; deleting the account's spaces does it without a redeploy.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Space, member, control change, sealed change, causal past | As in RFC 0002 and RFC 0008. |
| Deletion | A space deletion, entry type 9: a control change that deletes the space it is written in. |
| Performer | The admin member that writes the deletion. |
| Sign-off | The account sign-off of a space deletion: an account key's signature over the space id and the performer ([Account sign-off of a space deletion](#account-sign-off-of-a-space-deletion)). |
| Provisional deletion | A deletion whose performer's own account signed it off, in a space whose members all belong to that account. |
| Take-back | A deletion take-back, entry type 10, that ends a provisional deletion before it is final. |
| Expiry | The date a space's genesis names, after which the space is deleted without a deletion entry. |
| Proof | The control changes of a deleted space, which a member needs to check the deletion. |
| Tombstone | What the relay keeps of a deleted space for good: its id, the deletion's change id or the expiry, and when the relay purged it. |
| Purge | The relay's deletion of a space's stored data once its deletion is final or its expiry has passed. |

## Who may delete a space

**An admin performs, a second account signs off.** A deletion cannot be undone, removes every member's data and ends the space for everyone, so it follows the rule GENESIS.md gives every job that cannot be undone: a second account signs it off. The rule is RFC 0008's for an erasure, so one comparison of accounts serves both ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)):

- The **performer** must be an admin in the state of the deletion's causal past. An erasure's performer may be a writer; a deletion also ends every membership, which only an admin may do.
- The **sign-off** must come from an account that holds an admin member in that state and is not the performer's account, compared by account key and by recovery key, as RFC 0008 compares them.
- When exactly one account holds an admin member there, and it is the performer's, another account that holds a writer member may sign off, as for an erasure. A reader never signs off.
- **In a space whose members all belong to one account**, that account signs off its own deletion, and the deletion is provisional for 7 days ([Final and provisional](#final-and-provisional)). This is the case of a person's private spaces and of the account space.

A stolen admin device alone therefore cannot delete a shared space, and a stolen device of a one-account space can delete it only provisionally, which another device of the account sees and can take back within 7 days. RFC 0008 gives the same reasoning for a provisional erasure.

**A deletion is a work order**, as an erasure is. Until the work-order RFC defines how one is claimed and validated, the SDKs delete with an interim call and a sign-off the app carries as text, as `Db::erase` does for an erasure (Q9; [What changes for developers](#what-changes-for-developers)).

**Not taken (Q1).** Any admin, at once: one admin, or a thief with one admin device, could destroy a team's shared space for every account in it, which no other right in RFC 0008 allows; today an admin can remove the others, but they keep their copies. Any admin, with 7 days in which any admin may take it back: a shared space would depend on another admin being online within the 7 days, and the deleting admin could simply delete again.

## The deletion in the log

A deletion is a control change, so that the relay can read and check it without a key and every member reaches the same verdict, as for a shred entry. Two entry types join RFC 0008's table, the next free numbers after the erasure decision:

| Entry type | Name | Right its author needs |
| --- | --- | --- |
| 9 | Space deletion | admin, plus the sign-off of [Who may delete a space](#who-may-delete-a-space) |
| 10 | Deletion take-back | admin, of the provisional deletion's performer's account |

### Space deletion

```text
space deletion (entry type 9)
└── 8  sign-off           the account sign-off of a space deletion, over the space id
                          and the performer's member id
```

The space is the change's own space, named in its header, so the body does not name it again. The deletion is provisional when every member in the state of its causal past belongs to the performer's account and the sign-off is that account's. A sign-off by an account key that the deletion's causal past supersedes is not valid, as for every sign-off ([RFC 0008, "Account key statement entry"](0008-membership.md#account-key-statement-entry)).

### Deletion take-back

```text
deletion take-back (entry type 10)
└── 8  deletion           change id of the provisional space deletion
```

Its author must be an admin, in the state of its causal past, of the account that performed the deletion, and the deletion must be provisional and in its causal past. It mirrors RFC 0008's erasure decision with key 9 false. There is no finalize entry, because a provisional deletion becomes final by the relay's clock ([Final and provisional](#final-and-provisional)). Reusing entry type 8 with a flag was not taken: its key 8 names a shred, and its rules are an erasure's.

### Account sign-off of a space deletion

A new signed format for RFC 0003, beside the account sign-off of a shred:

```text
sign-off (CBOR map, canonical)
├── 1 account key        32 bytes
└── 2 signature          64 bytes, over
                         H("nocentraldb/space-deletion-sign-off" || space id (16 bytes) ||
                           performer member id (32 bytes))
```

Its own context string keeps a deletion sign-off from passing as a shred sign-off, and the other way round. Replaying it gains nothing: it lets the same performer delete the same space, which happens once. The bytes and test vectors follow RFC 0003's other formats and RFC 0008's vector generator.

### The verdict

A deletion is judged like a shred ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)):

- **It is accepted when it is valid when written**: in the state of its causal past, its author is an admin and the sign-off is valid. No revocation excludes it, and no later change rejects it. The sign-off is the defence, as for a shred.
- **A holder that lacks part of its causal past gives it no verdict.** The deletion waits, with no effect, until sync fills the gap.
- **Of several accepted deletions**, a final one wins over a provisional one, and a provisional one takes effect only while no take-back of it is accepted. All of them delete the same space.
- **Changes concurrent with the deletion**, or written after it by a member that had not seen it, are deleted with the space. That is the point of the deletion, and the SDK counts them ([What each member's copy does](#what-each-members-copy-does)).

## Final and provisional

A deletion that a second account signed off is **final when accepted**, on every member and at the relay.

A provisional deletion is final **7 days after the relay accepted it**, unless the relay accepted a take-back of it before then. The relay keeps the time it accepted each provisional deletion, as it keeps the time of each provisional shred, and its hourly sweep makes the deletion final once the 7 days have passed ([What the relay deletes, and when](#what-the-relay-deletes-and-when)). A take-back that reaches the relay after that gets `space_deleted`.

**While provisional,** every member that accepted the deletion keeps its copy and the relay keeps the space, so a take-back loses nothing. The SDK refuses writes into the space, shows the deletion in the space status with its age, and gives every device of the performer's account a notice when it first holds it, so the account's owner sees a deletion by a stolen device while it can still be taken back. A member that is offline keeps writing until it learns of the deletion; those changes go with the space.

**Why the relay's clock decides here, though RFC 0008 lets no clock finalize an erasure.** RFC 0008 finalizes a provisional erasure only through a signed erasure decision in the log, because destroying the person key is the one effect a member cannot undo, and members would otherwise take it on the relay's word. A deletion differs in two ways:

- **Its irreversible step is the relay's.** What a deletion destroys for good is the relay's copy: the purge. A member that deleted its copy while the relay still held the space would lose nothing, since it could pull it again. Members still delete only on a deletion they checked, never on the relay's word alone ([What each member's copy does](#what-each-members-copy-does)).
- **Its main use takes away the devices that would finalize it.** An account that deletes itself deletes its spaces and then its devices. With a finalize in the log, no device would be left to write it after 7 days, and the spaces would stay at the relay for good.

**Not taken (Q2).** A finalize written by a device of the performer's account after 7 days, as for an erasure: an account that deletes itself would never finalize, which defeats account deletion. Each member finalizing when its own clock passes 7 days: members and the relay would disagree about a take-back that arrives late, the divergence RFC 0008 turned down for an erasure.

**In island mode**, without the relay, a final deletion takes effect on every member that accepts it. A provisional one stays provisional until a member reaches the relay, since only the relay's clock finalizes it.

## A space that expires

The owner decided that an ad-hoc space takes an expiry date at creation, after which each member drops its copy and its keys and the relay drops the log; that a member offline past the date keeps its copy until it comes back; and that the expiry is metadata the relay sees (2026-11-30, NOC-528).

**The expiry is a key of the genesis.** The creator names it when it writes the genesis, as a time in Unix seconds:

```text
genesis (entry type 0), one new key
└── 64 expires at         uint, Unix seconds; "may ignore"
```

It sits in the genesis, readable, because the relay must purge by it, and every member holds the genesis before it can open anything of the space. Key 64 is the first of the "may ignore" range ([RFC 0002, "Versioning"](0002-change-and-log-format.md#versioning-old-clients-keep-what-they-do-not-understand)): a core that does not know it folds the genesis as if the key were absent, so it can still join; it keeps its copy past the date until it is upgraded, which [What this does not do](#what-this-does-not-do) states. A "must understand" key was not taken: an older core could not open the space at all.

**No sign-off and no deletion entry.** An expiry needs neither, because nobody decides anything when it passes: the creator stated the date before the space held anything, and every member joins a space whose genesis names it. The SDK's notice on adding a member to an expiring space names the date. That is also why the date cannot change (Q4): a later date would be a new decision about data the members wrote under the old one.

**Who acts, and by which clock.** Nobody writes anything. When the relay's clock passes the date, the relay purges the space as for a final deletion. When a member's own clock passes it, the member deletes its copy, whether or not it can reach the relay. Each acts by its own clock, unlike a provisional deletion, because an expiry has no take-back for the clocks to disagree on: every copy ends deleted, only some a little earlier. A member whose clock runs late keeps writing until its clock passes the date; the relay refuses those changes with `space_deleted`, and they go with the space. The SDK refuses writes once the device's own clock is past the date.

**An expiring space can still be deleted early**, by a deletion as above.

**Which spaces may carry an expiry (Q3).** The decision names ad-hoc spaces. The transcripts of [The problem today](#the-problem-today) live in ordinary shared spaces, which would need the same date. Recommended: any space, set at creation. Not taken: ad-hoc spaces only, which would make an app that wants a transcript to expire create it as an ad-hoc space although no sub-agent is involved.

**Not taken.** A deletion entry written at creation with a "not before" time: it would need a sign-off for a decision nobody takes later, and a deletion's verdict reads no clock. A member's SDK writing a deletion when the date passes: it needs a member online at the date, and a crashed agent leaves the space behind, the cost the owner weighed against option 1 on NOC-528. Expiry only on the members' side, with the relay keeping the log: the relay would keep data past its use (NOC-528, option 3, not taken).

## What each member's copy does

**On accepting a final deletion that it could check, or when its clock passes the expiry,** a member's core does, in one SQLite transaction:

1. It deletes every row of the space: its frames in the log, its parked changes, its rows in every view table and index, its control state, its pending links and held shreds, and the mapping of ad-hoc copies to their sources. Every row of the view carries its space id ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives)), as leaving a space already uses.
2. It forgets the space's keys: the space key generations and person keys it holds in memory. None is on disk unwrapped: space keys are on disk only inside key envelopes, which are frames of the log, and person keys never are ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).
3. It records the deletion in a new table, `deleted_spaces`: the space id, the deletion's change id and frame or the expiry, and when this device deleted the copy. The core then refuses every change of that space, from the relay or from another member, refuses an add to it and never syncs it again. After a relay epoch changes, it pushes the deletion again, so a relay restored from a backup learns it ([Restores](#restores)).

After the transaction it checkpoints the WAL with `TRUNCATE`, as after a shred or after leaving a space, and `secure_delete` has overwritten the freed pages ([RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext)). The limits on flash storage that RFC 0006 states stay.

**The app is told.** The SDK removes the space from `db.spaces.list()` and ends its subscriptions, and reports `spaceDeleted` with the number of the member's own changes in that space that the relay never confirmed, so that work lost with the space is never lost silently (principle 3). A reference into the deleted space from another space reads as missing, as a reference to a space the member does not hold.

**Checking the deletion.** A member deletes its copy only on a deletion it has checked against its causal past, or on the expiry in its own genesis, never on the relay's word alone: a relay can withhold changes, but it must not be able to make members destroy data. A member that holds the deletion's causal past checks it at once. One that lacks part of it, because it was offline while members changed, reads the space's control changes through `keys`, which the relay keeps serving for a deleted space ([The relay's answer to a deleted space](#the-relays-answer-to-a-deleted-space)). If the relay no longer holds them, the member cannot check the deletion: the SDK reports the space as `spaceGone`, keeps the copy, and lets the app discard it locally with `space.discard()`, which deletes it as above without a checked deletion.

**Who never deletes:**

- **A former member.** The relay serves it nothing of the space, and its copy is its own ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)).
- **A member that never comes back**, and a device that is lost.
- **A member whose core is older** than this RFC. It parks entry type 9 as an entry type it does not know and ignores genesis key 64, and keeps its copy until it is upgraded. The relay answers it `space_deleted`, which it treats as an unknown error, and it stops syncing the space.
- **A modified client**, which can ignore the deletion and the expiry.

## What the relay deletes, and when

### On accepting a deletion

The relay runs RFC 0008's fold over its log plus the deletion, as for every control change, and checks the sign-off. When it accepts a deletion:

- **A final deletion** is appended, and in the same atomic step the relay marks the space deleted in its `spaces` record. From then on it serves the space only as a deleted space ([The relay's answer to a deleted space](#the-relays-answer-to-a-deleted-space)) and ends every subscription to it with `space_deleted`. The purge follows.
- **A provisional deletion** is appended, and the relay records when it accepted it. It keeps serving the space, so members learn the deletion and can take it back. When the relay accepts a take-back, it drops that record; when its sweep finds a record older than 7 days, it marks the space deleted as for a final deletion.

**An expiring space** is marked deleted by the same sweep once the relay's clock passes its expiry. The relay keeps the expiry in the space's `spaces` record when it accepts the genesis, and refuses every push to the space after it, so nothing is appended between the date and the sweep.

### The purge

The relay deletes, for the space:

| What | RFC 0007's AWS backend | The SQLite and Postgres backends |
| --- | --- | --- |
| Sealed changes, and their change ids | Items of `log` and `changes` | Rows of the log |
| Frames above 8 KiB | Objects under `frames/<space id>/` in S3 | Rows |
| Uploads begun for the space | Items of `uploads`, and their objects in S3 | Rows |
| The person-key store | Items of `person_keys` | Rows |
| Subscriptions | Items of `connections` | In memory |
| Control changes and the generation graph | Kept for 90 days, then deleted (Q5) | The same |

The SQLite backend purges in one transaction, with `secure_delete` on. On AWS a large space does not fit into one Lambda invocation, so the relay deletes in bounded runs that resume where the last one stopped, from the hourly sweep that already removes orphaned frames ([RFC 0007, "How large changes go to S3"](0007-relay.md#how-large-changes-go-to-s3)). Every purge completes within a day of the deletion becoming final or the expiry passing. DynamoDB charges a write per deleted item, about 3 cents per 10,000 changes in eu-central-1 at on-demand prices, so a deletion adds no noticeable cost.

### What the relay keeps

- **The tombstone, for good:** the space id, the deletion's change id or the expiry, and when the relay purged the space, about 50 bytes. It keeps a stale member from bringing the space back: a member that was offline since before the deletion would otherwise push the whole log again, genesis first, the way members repopulate a relay that lost data ([RFC 0007, "Restores and the relay epoch"](0007-relay.md#restores-and-the-relay-epoch)). The relay answers `space_deleted` to a genesis or any change for a tombstoned space. The space id derives from its creator and a nonce, so no other space can need the same id.
- **The control changes, for 90 days (Q5):** so that a member that returns within 90 days can check the deletion through `keys` and delete its copy. After 90 days only the tombstone remains, and such a member gets `spaceGone`. An expired space needs them for nothing, since every member holds its genesis; the relay keeps them the same way for one rule.

**Not taken (Q5).** Keeping the control changes for good: they hold member ids, certificates and account keys, metadata the relay should not keep longer than it needs ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). Keeping them 35 days, as long as the backups: a laptop left in a drawer for six weeks would come back to `spaceGone`. Keeping no tombstone: a stale member would bring the space back.

**A space's place in its account's allowance (Q6).** An admitted account may create as many spaces as its admission's `spaces` count allows, and an account the relay does not list may create one ([RFC 0015, "How the relay takes it"](0015-relay-admission.md#how-the-relay-takes-it); [RFC 0007, "What the relay checks"](0007-relay.md#what-the-relay-checks)). Recommended: a purge lowers the count of an admitted account by one, and leaves an unlisted account's one space used, so that an app that puts each transcript into a space of its own does not run out of its count, while an unlisted account still cannot use the relay as free storage by deleting and creating again. Not taken: a purge that frees neither, which makes such an app raise `spaces` in every new admission for spaces that no longer exist; and one that frees both.

### The relay's answer to a deleted space

A new error code joins RFC 0007's table:

| Code | When | What the member does |
| --- | --- | --- |
| `space_deleted` | The space was deleted or has expired. It answers every push, pull and subscribe for the space, a genesis included, and the `person-keys` requests. While the relay keeps the control changes, and only for a member id the space ever held, key 6 holds the deletion's entry, `{1: position, 2: accepted at, 3: frame}`; an expired space's answer carries none. | Check the deletion, reading the control changes through `keys` if its causal past is missing, or check the expiry in its own genesis; then delete the copy. Without either, report `spaceGone` and keep the copy. |

**`keys` keeps answering** for a deleted space while the relay keeps its control changes, and only to a member id the space ever held, as RFC 0007's key 5 reveals a removal only to the member it removed. Its answer is the one RFC 0007 defines, from the control changes the relay kept. A new request for the proof, as the first draft of this RFC had, was not taken: `keys` already returns every control change of a space in pages, and a pull, which promises dense positions, cannot serve a log whose sealed changes are gone.

### Restores

A restore from DynamoDB point-in-time recovery would bring a deleted space back, with every change before the restore point and without the tombstone, if the deletion came after it. So on AWS the relay also writes each tombstone as an object under `tombstones/<space id>` in S3, which a DynamoDB restore does not touch, and RFC 0007's restore procedure gains a step after re-applying the shreds: the relay purges every space it finds there again, before it serves any request. Members that hold the deletion push it again after the new epoch, as a second path. An expired space needs neither: the restored genesis names its expiry, and the sweep purges it again.

## The space key needs no shred of its own

RFC 0003 erases a person by destroying a key, because the person's fields stay in the log for good and only the key can go. A deleted space keeps nothing in the log, so the question is whether destroying the space key reaches anything that deleting the log does not (Q7). It does not:

- **The space key lives in the log.** Each generation is on disk only inside key envelopes and the key chain, which are frames of the log ([RFC 0003, "The space key"](0003-keys-and-cryptography.md#the-space-key)). Members hold the unwrapped generations in memory. Deleting the log, at the relay and on each member, deletes every stored copy of the key.
- **What survives the deletion would survive a shred too.** The relay's backups keep the envelopes for up to 35 days, wrapped to member keys that the deletion does not touch, since a member key serves all of a member's spaces. A member that obtains such a backup can read the space, as it could while it was a member; RFC 0003 says the same of person-key records in backups. A former member, a device that never comes back and a modified client keep the key and the content whatever members destroy.

So the deletion deletes the key with the log and adds no key format. **Not taken (Q7):** a space-key record at the relay, deletable like a person-key record, under which envelopes would wrap the space key. It would change RFC 0003's key hierarchy and wire format, the record would sit in the same backups for the same 35 days, and it would reach no reader the deletion misses.

The compaction RFC must keep this true: an archive of a space is a further copy of its content and its key envelopes, which a deletion must purge too.

## Deletion and erasure

| | Erasure | Deletion | Expiry |
| --- | --- | --- | --- |
| What goes | One person's personal fields, in every space the performer reaches | Everything of one space: content, personal fields, membership, keys | The same as a deletion |
| How | A person key is destroyed; the ciphertext stays | The ciphertext and the keys are deleted | The same as a deletion |
| Who signs off | A second account with an admin member; provisional in a space with one account | The same | Nobody: the creator stated the date in the genesis |
| Final by | An erasure decision in the log, or acceptance | Acceptance, or the relay's clock for a provisional one | Each holder's clock |
| The audit | Survives: the shred, its sign-off and the acknowledgements stay in the log | Goes with the space; the tombstone, and the control changes for 90 days, remain | The same as a deletion |

- **A deletion is not an erasure of the person.** It writes no shred entries: the person keys go with the person-key store and the members' memory. A person whose data sits in other spaces is not erased there. An app that deletes an account also erases the person where its data stays, in shared spaces, with an erasure and a second account's sign-off ([RFC 0009, "Personal fields"](0009-sdk-api.md#personal-fields)).
- **A deletion removes the erasure audit of its space.** The acknowledgements of past erasures in the space go with its log. Whether a space that held personal data may be deleted without keeping that audit is a question for each data protection officer; the tombstone shows that the space was deleted, and when.
- **A provisional erasure in a space that is deleted** ends with the space: its person key is gone with the store, whether or not a finalize came.
- **An erasure running across spaces** skips a deleted space, which the database no longer holds, and reaches a provisionally deleted one, which may still be taken back.
- **Whether deleting ciphertext counts as erasure** is for each data protection officer to decide. This is a design, not legal advice.

## Deleting an account's spaces

An account is a recovery key and the account key it names, held by the account's devices ([RFC 0010](0010-accounts.md)). Deleting an account means deleting what it holds alone and leaving what it shares. The SDK of one device of the account does it in one call, from the account space, which lists the spaces each device of the account belongs to ([RFC 0010, "The account space"](0010-accounts.md#the-account-space)):

1. **It sorts the spaces.**
   - A space whose members all belong to the account: **deleted**, signed off by the account itself, so provisionally for 7 days.
   - A space shared with another account that also holds an admin member: **left.** An admin device of the account removes the account's other members from it, then leaves; where the account holds no admin, each of its members on this device leaves, and the SDK lists the others for the app.
   - A space shared with another account where only this account holds admin members: **stopped.** The SDK refuses with `lastAdmin` and names these spaces, before it deletes or leaves anything. The app hands the admin role to a member of another account, or deletes the space with that account's sign-off, and calls again.
2. **It deletes and leaves** the spaces in that order, and the account space last, provisionally, so that every other device of the account still learns of the deletion and can take it back within the 7 days.
3. **It returns** what it deleted, what it left, the spaces it could not reach, and a notice, `accountDeleted`, that says what the deletion does not reach.

**Then the database.** After the call, the app may close the database and delete it with `nc.deleteDatabase` (NOC-531). The deleted and left spaces then hold no changes the relay has not confirmed, so that call does not refuse for them. A device that keeps the database until the 7 days pass can still take the deletion back; one that deletes its database at once can no longer, and the relay purges after 7 days. Recovery with the recovery code does not bring the deleted spaces back once the relay purged them.

**What account deletion leaves.** The account's content in shared spaces stays: it is the team's data, its signatures name the account's members, and only an erasure removes its personal fields. Its member certificates stay in the control changes of every shared space it was in, as metadata the relay and the other members hold. Its agents running elsewhere keep their copies, as every removed member does. What a relay keeps about the account itself, such as its admission, is the subject of NOC-526.

**Not taken (Q8).** Deleting every space where the account holds an admin, shared ones included, with the other accounts' sign-off: one person leaving a team would delete the team's space, and the call would wait for every other account. Leaving a shared space even as its last admin: the space would lose its last admin, which the SDK refuses everywhere else ([RFC 0009, "Spaces"](0009-sdk-api.md#spaces)).

## What changes for developers

A sketch, in TypeScript. The public names are the owner's to decide with RFC 0009's API review, and RFC 0009 takes them in a later change; the interim calls give way to the work-order RFC (Q9):

```ts
// A space that expires: the date is fixed at creation.
const transcript = await db.spaces.create({ expiresAt: new Date("2027-01-31") });

// On a device of the second account: sign off a deletion it was asked for.
const signOff = await db.account.signOffDeletion(request);

// On the performing admin's device:
const request = project.deletionRequest();          // text the app carries to the other account
const deleted = await project.delete({ signOff });  // or project.delete() in a one-account space
deleted.notice;      // { code: "spaceDeleted", text: "Members that are offline delete their copy when they come back. Former members keep theirs." }
deleted.provisional; // true in a space with one account: final in 7 days unless taken back
deleted.unconfirmed; // the number of this member's changes the relay never confirmed

await project.takeBackDeletion();                   // within the 7 days, by an admin of the same account

const gone = await db.account.delete();             // deletes the account's own spaces, leaves shared ones
gone.notice;         // { code: "accountDeleted", text: "..." }
```

- **New reports**: `spaceDeleted` when a deletion or an expiry takes effect on this member, a provisional deletion in the space status while it can be taken back, and `spaceGone` when the relay says the space was deleted but the member cannot check it.
- **New refusals**: a write into a provisionally deleted or expired space, and `lastAdmin` from `db.account.delete()`.
- **`space.discard()`**, which today deletes a local ad-hoc space only, also deletes the local copy of a space the SDK reports as gone.
- **The account space** cannot be deleted with `space.delete()`; only `db.account.delete()` deletes it.

## What this does not do

- **Former members keep their copies**, as RFC 0003 says of every removal. Deleting a space does not reach them.
- **A device that never comes back** keeps its copy and its keys. One that comes back after the relay dropped the control changes, 90 days after the deletion, cannot check it, and keeps its copy until the app discards it. A device offline past an expiry keeps its copy until it comes back and its clock reads the date, or for good if it never does.
- **A member on an older core, or a modified one,** keeps its copy, also past an expiry.
- **The relay's backups** keep the space's ciphertext and envelopes for up to 35 days, as they keep a shredded person-key record ([RFC 0007, "Restores and the relay epoch"](0007-relay.md#restores-and-the-relay-epoch)). The relay and anyone who steals a backup cannot read them; a member that obtains one could, as it could while it was a member.
- **The relay sees what a deletion reveals.** It sees when a space is deleted and by which member, and an expiry date from the space's first change on. The relay's logs keep the space id and member ids for their retention, 14 days by default, and the tombstone keeps that the space existed and when it ended.
- **Copies outside the space stay:** exports, screenshots, an adapter's output, objects moved or copied into another space, and references to the space from other spaces, which read as missing.
- **The audit trail of the space goes**, apart from the tombstone and, for 90 days, the control changes. GENESIS.md promises that history moves to an archive instead of being dropped; a deletion drops it on purpose, signed off and reported.
- **Flash storage** may keep freed pages, as RFC 0006 states for every deletion on a device.
- **Changes written after the deletion or the expiry**, on an island or by a member that had not learnt of it, are deleted with the space. The SDK counts the ones the relay never confirmed, but cannot hand them back.
- **Clocks.** An expiry takes effect on each device by its own clock, so a device with a wrong clock deletes its copy early or late. The relay's clock decides what the relay keeps.

## Questions for the owner

Each question has its options and a recommendation. The expiry itself is decided (NOC-528); Q3 and Q4 shape it.

| | Question | Options | Recommended |
| --- | --- | --- | --- |
| Q1 | Who may delete a space? | **A.** An admin, with a second account's sign-off as for an erasure; a one-account space signs itself off, provisionally for 7 days. **B.** Any admin, at once. **C.** Any admin, with 7 days in which any admin may take it back. | A |
| Q2 | What makes a provisional deletion final? | **A.** The relay's clock: 7 days after it accepted the deletion, unless it accepted a take-back. **B.** A finalize in the log by a device of the performer's account after 7 days, as for an erasure. | A |
| Q3 | Which spaces may carry an expiry? | **A.** Any space, at creation. **B.** Ad-hoc spaces only, as NOC-528 names them. | A |
| Q4 | Can an expiry change after creation? | **A.** No: it is fixed in the genesis; to keep data longer, the app moves it to another space. **B.** An admin may move it later, with a new control change. | A |
| Q5 | What does the relay keep of a deleted space? | **A.** A tombstone for good, and the control changes for 90 days. **B.** The tombstone and the control changes for good. **C.** The tombstone, and the control changes for 35 days, as long as the backups. | A |
| Q6 | Does a purged space give back its place in the account's allowance? | **A.** An admitted account's count drops by one; an unlisted account's one space stays used. **B.** Neither. **C.** Both. | A |
| Q7 | Is the space key crypto-shredded? | **A.** No step of its own: the key goes with the log, and no key format changes. **B.** A deletable space-key record at the relay, under which envelopes wrap the space key. | A |
| Q8 | What does deleting an account do to the spaces it shares? | **A.** Leaves them, and stops where the account holds the only admins, until the app hands the role on or deletes the space. **B.** Deletes every space where the account is an admin, with the other accounts' sign-off. **C.** Leaves them all, even as the last admin. | A |
| Q9 | Which calls come before the work-order RFC? | **A.** Interim calls in both SDKs, as for an erasure, replaced by the work-order RFC. **B.** No call until the work-order RFC. | A |

The public names in [What changes for developers](#what-changes-for-developers), the expiry option's among them, go to the owner with RFC 0009's change.

## Agreement with GENESIS.md

- **The relay never reads content.** A deletion and its sign-off carry ids, public keys and signatures, and an expiry carries a time. Nothing in this RFC carries a key or plaintext to the relay; the relay deletes ciphertext it could never read.
- **Every copy converges.** A deletion's verdict reads only its causal past, so every holder reaches the same one, and an expiry ends every copy the same way. A deleted space has no state left to differ; a copy that cannot check the deletion keeps the space as it was, the same as a member that never learnt of it.
- **Nothing is lost silently, and history moves to an archive.** This RFC goes against the second half on purpose: a deletion drops a space's history instead of archiving it. It is never silent: a deletion needs a second account's sign-off or 7 days in which the account can take it back, an expiry is stated before the space holds anything, every member is told, and its own changes the relay never confirmed are counted. **This RFC flags it to the owner**: GENESIS.md lists archiving, deleting a person's data and changing permissions as work orders, not deleting a space. If the owner takes this RFC, GENESIS.md should name deleting a space among the work orders, and its limits under "Shred and audit".
- **Say plainly what it does not do.** [What this does not do](#what-this-does-not-do) names each limit, and the notices say them to the developer.
- **A developer doesn't need to care about keys.** The SDK deletes and forgets every key; the app carries only the sign-off as text.
- **What must come back to the owner.** The control entries, the genesis key, the sign-off format and the relay error are wire format; the purge and the S3 tombstones write to AWS; and the public names are a developer's first view. Each waits for the owner's decision on this RFC.

## Follow-up tickets

This RFC changes no other RFC and no code. Once the owner decides, it leads to these tickets:

1. **The decided RFCs.** RFC 0003 gains the sign-off format and replaces "Deleting a space" under "Not defined here" with a link here; RFC 0008 gains entry types 9 and 10, their verdict and genesis key 64, and drops "Deleting a synced space" from what it does not cover; RFC 0007 gains `space_deleted`, `keys` for a deleted space, the purge, the tombstone and the restore step; RFC 0015 gains how a purge counts; RFC 0006 gains `deleted_spaces`; RFC 0009 gains the calls, reports and refusals under the names the owner decides. GENESIS.md is the owner's to change.
2. **The core.** Entry types 9 and 10, the sign-off, the verdict, the provisional state and the expiry in `ncdb-core`, with test vectors from RFC 0008's generator and cases in the convergence harness.
3. **The member's copy.** Deleting a space's rows, `deleted_spaces`, refusing its changes and adds, the WAL checkpoint, and pushing the deletion again after a new epoch.
4. **The relay core and the SQLite backend.** The checks, the tombstone, `space_deleted`, `keys` for a deleted space, the purge, the sweep for provisional deletions and expiries, and the backend trait's new calls, with the conformance suite.
5. **The AWS backend.** The purge in bounded runs from the hourly sweep, the tombstone in `spaces` and under `tombstones/` in S3, and the restore step in [Deploying the relay to AWS](../relay-deploy.md). It writes to AWS, so its deploy waits for the owner.
6. **The Rust SDK.** Deleting a space, the sign-off and its request as text, the take-back, the expiry at creation, `discard` for a gone space, and the reports.
7. **The TypeScript SDK.** The same.
8. **Account deletion in both SDKs.** `db.account.delete()` with the sorting, `lastAdmin`, and the account space last.
9. **The developer pages.** A page on deleting and expiring spaces and deleting accounts that states every limit, linked from the erasure page.
10. **The compaction RFC** must purge a deleted space's archive, as [The space key needs no shred of its own](#the-space-key-needs-no-shred-of-its-own) requires: a note on its ticket.

## How it is tested

- **The convergence harness** (RFC 0008): a deletion concurrent with a revocation of its performer, with a write on an island, with a second deletion, and with an add; a provisional deletion and its take-back; a deletion whose causal past a member lacks, which waits; an expiry passing on members whose clocks differ.
- **Test vectors** for both entry bodies, genesis key 64 and the sign-off, generated with independent libraries as RFC 0008's are.
- **The relay's conformance suite,** on SQLite and on the AWS emulator: after a purge, no table, row or S3 key holds the space id apart from the tombstone and, until it expires, the control changes; a stale member that pushes the whole log, genesis first, gets `space_deleted` and appends nothing; a provisional deletion is purged after 7 days on a clock the test controls, and not after a take-back; an expiring space is refused writes and purged after its date; a restore from before the deletion purges the space again before it serves.
- **A canary test on a member:** content and personal fields filled with recognisable values, the space deleted, the WAL checkpointed; the SQLite file and its WAL must hold none of the values.
- **SDK tests** in both SDKs for the calls, the reports, `lastAdmin`, an expiry at creation, and an account deletion that deletes, leaves and stops as [Deleting an account's spaces](#deleting-an-accounts-spaces) says.

## How this RFC relates to the others

It answers what [RFC 0003](0003-keys-and-cryptography.md#not-defined-here) and [RFC 0008](0008-membership.md#what-this-rfc-does-not-cover) left to a later RFC, and reuses RFC 0008's sign-off, verdict and provisional erasure without changing them. It adds to the storage, the errors and the restore procedure of [RFC 0007](0007-relay.md), to the allowance of [RFC 0015](0015-relay-admission.md), to the view of [RFC 0006](0006-local-view.md), to the account of [RFC 0010](0010-accounts.md) and to the calls of [RFC 0009](0009-sdk-api.md), each through a follow-up ticket once decided. `nc.deleteDatabase` (NOC-531) deletes a whole local database and reaches no relay; this RFC deletes a space everywhere. The work-order RFC will replace its interim calls, and the compaction RFC must purge a deleted space's archive.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0014` lists each decision whose topics name `rfc-0014`, with its date and its file.
