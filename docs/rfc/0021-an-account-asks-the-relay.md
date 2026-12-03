# RFC 0021: An account asks the relay what it keeps about it, and asks it to delete it

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-526 · Draft

This RFC lets an account ask a relay for everything the relay keeps about it, and ask the relay to delete what it can. Every operator of a relay has to answer a person who asks to see what is stored about them (GDPR Art. 15) or to have it deleted (Art. 17). Today the operator can do neither without searching tables by hand, and nothing says what may go and what must stay ([The problem](#the-problem)). The RFC lists what a relay keeps about one account, says how a device of the account proves it asks for that account, how the relay exports the items and deletes them, and what stays because other members need it.

It builds on the relay of [RFC 0007](0007-relay.md), the admission of [RFC 0015](0015-relay-admission.md) and the pairing mailbox of [RFC 0019](0019-pairing-through-the-relay.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0021 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Draft, for the owner to decide. It adds two requests and an export format to the relay protocol, an index and a list of forgotten identities to the relay's storage, and calls to both SDKs, which GENESIS.md reserves for the owner. Every choice names its options and a recommendation; [Questions for the owner](#questions-for-the-owner) lists them, Q1 to Q12. The text below describes the recommended answers.

**At 0.1.** Not built. No release has a request that exports or deletes what a relay keeps about an account; the [follow-up tickets](#follow-up-tickets) build it once the owner decides.

**Out of scope.** Deleting a synced space, even one only the account is in: whether that is pursued is open with the owner (NOC-772), and this RFC neither relies on it nor decides it. It deletes what the relay keeps about the account itself. How long a relay keeps a space's log, its memberships and its member keys, and what its logs are for (NOC-533). A receipt that proves an erasure to an auditor (NOC-770). The content of the account's spaces, which the relay cannot read: the person's own devices hold it, and an app exports it from the local view. A person who is not an account, such as a customer whose record an app keeps in personal fields: the relay cannot tell whose personal fields a person-key record holds ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)), so the app answers that person from a member's copy, and erases them with RFC 0008's erasure.

## Summary

| Question | Answer |
| --- | --- |
| Who may ask? | A device of the account, on its own connection. It shows its member certificate, and the relay checks it as it checks a device that follows the account's pairing mailbox (Q1). |
| Who answers? | The relay itself, through two requests, so that the operator answers without reading anything by hand. An operator tool runs the same two for a request that reaches the operator another way (Q2). |
| What does the export hold? | Every item the relay keeps under the account's identity, every member of the account it holds a certificate for, and per member every change, membership and record it wrote or that names it, with sizes and times; never a frame or a sealed byte (Q3). |
| What does a deletion remove at once? | The admission's until, spaces and admission key, the pairing mailbox record and every open pairing request or wait, and the uploads the account's members began. |
| What waits? | The count of spaces the identity created, the highest statement number and a guest's one-space record go once no member of the account is current in a space the relay holds (Q5). The relay deletes all of these on its own once no admission holds and no member is current (Q4). |
| What stays? | What other members need to check the log: the account's changes, membership entries, certificates and key envelopes in every space the relay keeps. They stay for as long as the relay keeps the space; how long that is, is NOC-533's and NOC-772's (Q6). Kept connection records stay for the period the operator chose (Q9), and the export names that period, not the records (Q12). |
| What does it not reach? | The relay's logs, which expire after their retention, the backups for 35 days, other members' copies, the account's other identities, and anything outside the relay. |
| What does the operator see? | In its logs: that an identity asked, which member, when, and how many pages. Not the export, unless it runs the operator tool. |

## The problem

A relay keeps metadata about every account that uses it, and some of it is personal data: a member id stands for a person's device or agent, the certificates link an account's devices across spaces, and an identity is a stable public key ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). The data sheet for relay operators lists it ([What a relay keeps](../relay-data-sheet.md)), and leaves two questions open that this RFC answers: whether an operator removes a former member's metadata when the person asks, and when an admission record, its count of spaces, the statement number and a guest's one-space record are deleted ([Where the RFCs say nothing yet](../relay-data-sheet.md#where-the-rfcs-say-nothing-yet)).

Three things make this harder than a lookup:

- **The relay does not know which members are an account's.** Its tables are keyed by space, member id and identity. A member's certificate names its account, but nothing finds every member of one account without reading every membership.
- **Much of it is part of shared, signed logs.** A member's changes, its add and its key envelopes are control and sealed changes in the logs of spaces other accounts still use. Each member checks each change against the author's key from the log ([RFC 0008, "Folding the membership state"](0008-membership.md#folding-the-membership-state)), and positions are dense ([RFC 0002](0002-change-and-log-format.md)).
- **Who asks must be proven.** A request from a stranger must not export an account's metadata, nor delete its admission.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Identity | The account's recovery key, or its account key when its certificates carry no statement ([RFC 0015, "The account's identity"](0015-relay-admission.md#the-accounts-identity)). |
| The account's members | Every member whose certificate the relay holds and whose statement names the identity, or whose account key is the identity when it carries no statement: devices, agents and sub-agents, current and former. |
| Present | An account is present on a relay while one of its members is current in a space the relay holds. |
| Export | The relay's answer to an access request: the items it keeps about one identity, in pages. |
| Forget | The relay's answer to a deletion request: it deletes what it can and names what it keeps, and why. |
| Identity records | What the relay keeps under the identity itself: the admission with the count of spaces created under it, the highest statement number, a guest's one-space record, the pairing mailbox record and the open pairing requests and waits. |

## What a relay keeps about one account

Every item, where it lives, and what the two requests do with it. The sections below explain each column.

| Item | Keyed by | In the export | On forget |
| --- | --- | --- | --- |
| An entry of the allowlist | The identity, in the operator's settings | Whether the identity is listed | Stays. The operator removes it from its settings and deploys again. |
| The admission: until, spaces and the admission key that signed it | The identity | Yes | Deleted at once. |
| The count of spaces the identity created under its admissions | The identity | Yes | Deleted once the account is not present (Q5). |
| The highest account key statement number seen | The identity | Yes | Deleted once the account is not present (Q5). |
| A guest's one space | The identity | The space id | Deleted once the account is not present (Q5). |
| The pairing mailbox record | The identity | Yes: it is public | Deleted at once. |
| Open pairing requests and waits | The identity | Their member, times and state; never the sealed bytes | Deleted at once. |
| Membership rows: public keys, certificate, grants with their from generations, revocations with their cutoffs | Space and member id | Yes, per space | Stays while the space exists (Q6). |
| Control changes the account's members wrote, and those that name them: their adds and removals, key envelopes to them | The space's log | Position, entry type, time and size | Stays while the space exists (Q6). |
| Sealed changes the account's members wrote | The space's log | Position, author sequence, generation, time and size | Stays while the space exists (Q6). |
| Person-key records the account's members wrote | Space and person-key id | The person-key id, the generation and the space | Stays until a shred deletes it, as today. |
| Uploads the account's members began | Upload id | Size, space and time | Deleted at once. |
| Connection records while a connection is open | Connection id | When, and which spaces it follows | End with the connection, as today. |
| Connection records kept after a connection ended | Connection id | The period the operator keeps them for; not the records (Q12) | Stay for the period the operator chose (Q9). |
| The relay's logs and API Gateway's access logs | CloudWatch Logs | Named, with their retention; not searched | Not reached: they expire after their retention. |
| Backups: DynamoDB point-in-time recovery | AWS | Named, with their retention | Not reached: they expire after 35 days. A restore deletes again ([Restores](#restores)). |

Network addresses are in no table: the relay holds them only while a connection is open, and the server writes them down only in access logs, if the operator turns those on ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)).

## Who may ask

**A device of the account, on its own connection (Q1).** The device sends its member certificate, with the account key statement it carries, in the request. The relay checks it from public data, as it checks a device that follows the account's pairing mailbox ([RFC 0019, "Who reads and who posts"](0019-pairing-through-the-relay.md#who-reads-and-who-posts)): the certificate's member id is the connection's; its kind is a device; the statement verifies under the identity it names, and the certificate under the account key the statement names; and the statement's number is no lower than the highest the relay has seen for that identity. A certificate without a statement verifies under its account key, which is then the identity. Otherwise the relay answers `not_allowed`.

The connection already proves that the device holds the member key ([RFC 0007, "Opening a connection"](0007-relay.md#opening-a-connection)), and the certificate proves that the account key certified that member key. So the request is the account's, without a new signed format and without the recovery code, which no device keeps.

**Agents do not ask.** A request about the whole account is the person's, and the person makes it from one of their devices.

**What a forget deletes, the account can rebuild.** The SDK fetches a new admission when the relay next refuses a genesis ([RFC 0015, "In the SDK"](0015-relay-admission.md#in-the-sdk)), and a device that follows the mailbox publishes its record again. A forget deletes nothing that other members need.

**Not taken (Q1).** Any member of the account, agents included: a request about the whole account would then come from members the person runs for a task, not from the person. A request signed with the account key, as text the person hands the operator: a new signed format for RFC 0003, and the operator would have to check it by hand; the operator tool reaches the same end with the app's own sign-in ([Who answers](#who-answers)). A request signed with the recovery key: the person would type the recovery code for a routine request, which RFC 0010 keeps for losing devices.

## Who answers

**The relay answers itself (Q2).** The SDK sends the request, and the relay builds the export, or forgets, from its tables. The operator reads nothing and decides nothing for a request that comes this way: the app offers a button such as "download what the relay keeps about me", and the person has the answer in seconds.

**An operator tool for the rest.** A person may ask the operator by mail, or the app's backend may answer a request on the person's behalf. The operator runs `ncdb-relay account export <identity>` or `ncdb-relay account forget <identity>`, the same two requests from the command line, against the relay's storage: a self-hosted `ncdb-relay` directly, the AWS relay through a function the deploy guide names. The operator proves who asks its own way: an app's backend already maps its user to the identity in its directory ([RFC 0015, "A user's journey"](0015-relay-admission.md#a-users-journey)), so the person signs in to the app as for anything else. The tool also deletes one identity's records when RFC 0015 asks the operator to: to withdraw an admission at once, or to delete what a leaked admission key admitted ([RFC 0015, "What it does not do"](0015-relay-admission.md#what-it-does-not-do)).

**Not taken (Q2).** The operator alone, by hand: every request would cost the operator a search through the tables, and the operator would read the export each time. The relay alone, without a tool: a person who asks by mail, or an app whose devices are gone, could not be answered.

## Finding the account's members

The relay keeps, on each membership row, the identity its certificate names, and an index by identity (Q8). It writes the identity in the effect that writes the row, from the certificate it already reads to apply "Who may create a space" ([RFC 0007, "What the relay checks"](0007-relay.md#what-the-relay-checks)). A sub-agent's certificate names its parent's account key, so the relay takes the identity from the statement the certificate carries or, where it carries none, from the statement it has seen for that account key.

| Backend | The index |
| --- | --- |
| SQLite and Postgres | A column `identity` on the membership rows, with an index on (identity, member id, space id). |
| DynamoDB | An attribute `identity` on each `members` item, and a global secondary index `by_identity`, sorted by member id and space id. Existing items get the attribute in a one-time backfill that reads the table once. |

The index tells the relay nothing it does not know: it already learns which members share an account from their certificates ([RFC 0010, "What the relay learns"](0010-accounts.md#what-the-relay-learns)). The same index answers whether an account is present, with one query that stops at the first current row.

**Not taken (Q8).** Reading every membership row for each request: a scan of the whole `members` table, which grows with every space and member on the relay, for every request of every account. The SDK naming the account's members: the relay could not tell whether the list is complete, and a device does not know every member, such as a former device it removed.

## The export

The device sends `account-export`, and the relay answers in pages, as it answers `keys` ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)): each page is one message of at most 23 KiB, and a page that does not end the export carries `next`, which the device sends back as `after`.

**What it holds (Q3).** First the identity records, then, for each of the account's members, its public keys, its certificate, and for each space it was ever in: its grants and revocations, and every change of the space's log that it wrote or that names it, with the position, the entry type or `sealed`, the author sequence and generation of a sealed change, the time the relay accepted it and the size of its frame. Then the person-key records the members wrote, the uploads they began, the connections of its members that are open, and the connection records, logs and backups that hold more, each with its retention. Each item is a CBOR map in RFC 0002's deterministic profile; the SDK turns the pages into one JSON document the app saves or shows (Q11).

**What it never holds.** A frame, a sealed request or answer, a wrapped person-key record or a key envelope's bytes: the relay cannot open them, and the person's devices hold the frames already. Nothing of another account, apart from the member ids and positions of the control changes that name the account's members, such as the admin who added one.

**How often.** One export per identity at a time, and at most four per day; the relay answers a fifth with `rate_limited` and the time until the next. An export reads the log of every space the account's members were ever in, which on DynamoDB bills a read unit per 4 KB read ([RFC 0007, "Joining a space"](0007-relay.md#joining-a-space)).

**Not taken (Q11).** JSON on the wire: every other message is a CBOR map, and the relay would carry a second encoding.

**Not taken (Q3).** A summary per member and space, with counts, bytes and the first and last time: smaller, but it would show the person less than the relay keeps, and GDPR Art. 15 asks for a copy of the data, not a description of it (principle 4). The frames themselves: ciphertext only the person's own devices can open, which they already hold.

## Forget

The device sends `forget-account`, and the relay answers `forgotten`, with what it deleted and what it kept, each kept item with its reason and, where there is one, the time it goes. A second request deletes what the first could not, and costs nothing when nothing is left.

### What goes at once

The admission's until, spaces and admission key, the pairing mailbox record, every open pairing request and wait, and every upload the account's members began. Each of them serves only what the account does next on the relay: an admission lets it create spaces, the mailbox and the pairings let it pair devices, and an upload carries a change it has not pushed yet. The account creates no space and pairs no device after it asked to be forgotten, and if it does, the SDK rebuilds both as it builds them the first time.

### What goes once the account is not present

The count of spaces the identity created under its admissions, the highest statement number and a guest's one-space record are deleted only once no member of the account is current in a space the relay holds (Q5). While one is, all three still take part in the rule for who may create a space and who may follow the mailbox ([RFC 0007, "What the relay checks"](0007-relay.md#what-the-relay-checks); [RFC 0019, "Who reads and who posts"](0019-pairing-through-the-relay.md#who-reads-and-who-posts)). The count stays because a later admission keeps it, so that renewing grants no new spaces ([RFC 0007, "Admit: present an admission token"](0007-relay.md#admit-present-an-admission-token)); a forget that deleted it would let the next admission grant them again. `forgotten` names the three as kept, with the spaces that hold them, so the app can finish leaving and ask again.

**The relay forgets on its own (Q4).** Once a day, the relay deletes the identity records of every identity whose admission has lapsed or that holds none, and that is not present. It answers the comment on NOC-526: an admission record lasts while it holds, and after that while the account is present, so that renewing it still grants no new spaces for the spaces the account created ([RFC 0007, "Admit: present an admission token"](0007-relay.md#admit-present-an-admission-token)). An account whose members have all left or been removed from every space leaves no identity record behind, even without asking: the next daily run deletes them.

**Not taken (Q4).** Deleting the records only when an account or the operator asks: an account that left without asking would keep them for good. Deleting an admission when it lapses: the next admission would start a new count, and an app that renews admissions would grant the spaces again each time.

**Not taken (Q5).** Deleting the count, the statement number and the guest record at once: the relay would apply those rules to an account still present without the records they read, and the next admission would start a new count.

### What stays, and why

**The account's changes, membership entries, certificates and key envelopes, in every space the relay keeps (Q6).** They are part of logs other members still use:

- **Other members check them.** A member that joins pulls the whole log and checks every change against its author's key, which an add names, back to the genesis ([RFC 0008, "Folding the membership state"](0008-membership.md#folding-the-membership-state)). Without the add of a former member, a new member would reject that member's changes, which every older member accepted: the copies would no longer converge (principle 2).
- **Positions are dense.** A member sees any gap in a space's positions as a lost change ([RFC 0007, "The backend interface"](0007-relay.md#the-backend-interface)). Removing a change leaves a gap, and rewriting the positions would change every member's cursor.
- **The content is the team's.** The account's sealed changes in a shared space hold the team's work, which the other members keep in their copies whatever the relay does. Removing them at the relay would lose them for every member that joins later, without telling anyone (principle 3).

So the relay keeps them for as long as it keeps the space. How long the relay keeps a space is not this RFC's: a retention for a space's log is NOC-533, and whether a synced space can be deleted is open with the owner (NOC-772). The personal fields inside them go by erasure, which destroys the person key and needs no change to the log ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). This answers the first question on NOC-526's comment: an operator does not remove a former member's member id, certificate, or the sizes and times of its changes from a space that other members still use, and the relay's answer says so for each such space.

**Not taken (Q6).** Blanking the certificate in the membership row only, while the log keeps it: the row is rebuilt from the log ([RFC 0007, "What the relay checks"](0007-relay.md#what-the-relay-checks)), and every member that pulls the log still reads the certificate, so it hides nothing. Rewriting the log without the account's entries: members would diverge, as above, and the relay would decide what a space contains, which it never does ([RFC 0007, "The relay in one page"](0007-relay.md#the-relay-in-one-page)).

**Person-key records the account's members wrote** stay until a shred deletes them, as today ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)). They are wrapped keys of the people whose data the space holds, not the account's own data, and only a shred with its sign-off removes one.

**Connection records the operator keeps (Q9).** An operator that keeps connection records after the connection ends keeps them for abuse investigation, for a period it chose ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). A forget does not end that period, which the operator chose for that purpose. `forgotten` names them with the operator's period. An operator that keeps none has none to name.

**Not taken (Q9).** Deleting kept connection records on a forget: it would defeat the reason the operator keeps them.

**The export names the period of kept connection records, not the records (Q12).** A store that keeps connection records marks an ended connection's items as ended, and every read takes them as gone, so the relay never delivers to them; its interface keeps its methods (decision 2026-11-26, NOC-532). Listing the kept records in the export would need a read that returns ended items, which that decision does not have. **Not taken (Q12):** such a read, used only by the export and the operator tool: it shows the person every record kept about them, as Art. 15 asks, but departs from NOC-532's choice that no read returns an ended item, and the owner decides whether to.

### An account that leaves the relay

An app whose person leaves calls, on one device of the account:

1. The calls that leave or remove the account's members from each space ([RFC 0009, "Spaces"](0009-sdk-api.md#spaces)). The spaces themselves stay at the relay; whether one can be deleted is open (NOC-772).
2. `forget-account`, which deletes the admission's until, spaces and key, the mailbox and the open pairings at once, and keeps the count of spaces created, the statement number and the guest record while a member of the account is still current somewhere.
3. Nothing more: once no member is current, the next daily run deletes the rest.

## In the protocol

RFC 0007 gains these messages, numbered by its rule: key 1 the type, key 2 the request id, then the fields in the order listed ([RFC 0007, "The keys of each message"](0007-relay.md#the-keys-of-each-message)).

| Message | Direction | Keys after key 1 |
| --- | --- | --- |
| `account-export` | member → relay | 2 req, 3 certificate, 4 after (absent on the first page) |
| `account-export` | relay → member | 2 req, 3 identity, 4 items, 5 next (absent on the last page) |
| `forget-account` | member → relay | 2 req, 3 certificate |
| `forgotten` | relay → member | 2 req, 3 identity, 4 deleted, 5 kept |

```text
item      = {1 kind (text), 2 space id (where one applies), 3 fields (map, by kind)}
deleted   = [kind (text), ...]
kept      = [{1 kind (text), 2 space id (optional), 3 reason (text), 4 until (Unix seconds, optional)}, ...]
reason    = "shared-log" | "present" | "kept-for-abuse" | "allowlist" | "logs" | "backups"
```

The kinds of an item are `listed`, `admission`, `statement`, `guest-space`, `mailbox`, `pairing`, `member`, `membership`, `entry`, `person-key-record`, `upload`, `connection` and `retention`; the follow-up ticket for the format fixes each kind's fields as keys and writes test vectors. `next` and `after` are opaque bytes of at most 64, which name where the relay stopped; an `after` the relay did not hand out gets `malformed`. The certificate travels as the bytes of RFC 0003's canonical map, with the statement it carries, as in `follow-mailbox`. A certificate that fails [Who may ask](#who-may-ask) gets `not_allowed`, and a request above the limits of [The export](#the-export) gets `rate_limited`, whose meaning in RFC 0007's table widens from a member's or a space's quota to an identity's limit on exports. No new error code is needed (Q10).

**Not taken (Q10).** An HTTP endpoint beside the WebSocket: a second channel to authenticate, which RFC 0007 did not take for push and pull ([RFC 0007, "Transport and encoding"](0007-relay.md#transport-and-encoding)). One request that both exports and forgets: a person who only wants to see would lose their admission.

## In the backend

The checks and the assembly of the export run in the relay core, as every check does; a backend only stores ([RFC 0007, "The backend interface"](0007-relay.md#the-backend-interface)). The interface gains:

- **The rows of an identity:** the membership rows whose identity it is, through the index, in member id and space id order, from a position.
- **Whether an identity is present:** whether one of those rows is current.
- **Forgetting an identity's records:** delete the admission's until, spaces and key, the mailbox record and the open pairings at once, and the count of spaces created, the statement number and the guest record only while the identity is not present, in one conditional step, so a genesis that would make the account present again cannot slip in between the check and the deletion.
- **The identities to sweep:** those with records, read in pages, for the daily run.

The export reads each space's log in the range the core asks for, as `keys` does, and the core filters the entries by author and by the member ids an entry names. On AWS, the daily run is a step of the hourly sweep that already removes orphaned frames ([RFC 0007, "How large changes go to S3"](0007-relay.md#how-large-changes-go-to-s3)), once a day, in bounded runs.

## Restores

A restore from point-in-time recovery brings back what the relay deleted after the restore point, an admission among it. So the relay keeps a list of the identities it forgot, with the time, for 35 days, as long as the backups: on AWS as objects under `forgotten/<identity>` in S3, which a DynamoDB restore does not touch, on the other backends in a table the restore procedure does not overwrite. RFC 0007's restore procedure gains a step after re-applying the shreds: the relay forgets every identity on the list again, before it serves any request (Q7).

The list keeps an identity the relay was asked to forget, for 35 days. It holds nothing the backups of those 35 days do not hold, and it goes when they go.

**Not taken (Q7).** No step: a restore would bring an admission back, which the account asked to delete, and nobody would notice. A list kept for good: it would keep every forgotten identity for longer than any backup that needs it.

## What the operator sees while answering

- **Through the relay:** its logs record, as for every request, the type of the request, the connection's member id, the identity, the time, the number of pages and the error code, never an item ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). The operator learns that an account asked to see or to be forgotten, and when.
- **Through the operator tool:** the operator sees the export it runs, which holds what its tables hold already, and the identity the person gave it.
- **Neither way** gives the operator a key, a frame, or anything of the content.

## What changes for developers

A sketch, in TypeScript. The public names are the owner's to decide with RFC 0009's API review, and RFC 0009 takes them in a later change:

```ts
// What the relay keeps about this account, as one JSON document the app saves or shows.
const report = await db.account.relayRecords();
report.identity;   // the recovery key in hexadecimal
report.items;      // every item, in the export's order
report.retention;  // the relay's logs and backups that hold more, and for how long

// Delete what the relay can delete about this account.
const forgotten = await db.account.forgetAtRelay();
forgotten.deleted; // ["admission", "mailbox", "pairing", "upload"]
forgotten.kept;    // [{ kind: "membership", space, reason: "sharedLog" }, { kind: "statement", reason: "present" }, ...]
forgotten.notice;  // { code: "relayForgot", text: "The relay keeps what other members need ..." }
```

The developer handles a document and a list, never a key (principle 5). The SDK refuses both calls on an agent, which has no say over the account.

## What this does not do

- **It does not reach the relay's logs.** They hold member ids, space ids and times for 14 days by default, or the period the operator set, and expire then. CloudWatch Logs cannot delete single events.
- **It does not reach the backups.** Point-in-time recovery keeps every table for 35 days. A restore forgets again ([Restores](#restores)); a backup someone copies out of the account is not reached.
- **It does not remove the account from spaces it shares.** Its changes, entries, certificates and envelopes stay there for as long as the space, because other members need them ([What stays, and why](#what-stays-and-why)). Only an erasure removes the personal fields inside them.
- **It does not reach other members' copies,** which hold the same changes and certificates, nor former members, nor devices that never come back.
- **It does not reach the operator's own records**: its allowlist, its app's directory, its mail with the person, and whatever it put around the relay, such as an authorizer or a proxy with its own logs.
- **One identity at a time.** A person with two accounts, or with accounts that RFC 0010 links, asks for each one. A database drawn before RFC 0010 is built has the account key as its identity, and asks under that.
- **It does not prove the deletion to an auditor.** `forgotten` tells the device what the relay says it deleted; a receipt an auditor can check is NOC-770.
- **It is not legal advice.** Which items are personal data, what the person must be told and what may be kept are the operator's to decide, with the data sheet as the starting point ([What a relay keeps](../relay-data-sheet.md)).

## What it costs

On AWS, at RFC 0007's list prices:

- **The index:** one more attribute on each `members` item and a global secondary index, which costs a write unit per item written and its storage: below a cent a month for a small team. The one-time backfill reads the table once.
- **An export:** a read of the log of every space the account's members were in, a read unit per 4 KB. An account whose members were in 20 spaces of 30,000 changes of about 1 KiB each reads about 660 MB: about 160,000 read units, about 0.02 USD, plus a few hundred Lambda invocations and API Gateway messages for the pages. At four exports per identity per day at most, an abusive account costs at most about 2.40 USD a month.
- **A forget:** a few writes, and one S3 object for 35 days.
- **The daily run:** a read of the identity records, in pages, and one query of the index per identity: cents a month for 10,000 accounts.

Nothing changes the ceiling on the project's own relay ([RFC 0015, "Abuse and cost"](0015-relay-admission.md#abuse-and-cost)).

## Questions for the owner

Each question has its options and a recommendation.

| | Question | Options | Recommended |
| --- | --- | --- | --- |
| Q1 | Who may ask? | **A.** A device of the account, on its own connection, with the certificate check of the pairing mailbox. **B.** Any member of the account, agents included. **C.** A request the account key signs, as text the person hands the operator. | A |
| Q2 | Who answers? | **A.** The relay itself, through two requests, and an operator tool for requests that reach the operator another way. **B.** The operator alone, by hand. | A |
| Q3 | What does the export list? | **A.** Every item, each change of the account's members with its position, sequence, generation, time and size, in pages; at most four exports per identity per day. **B.** A summary per member and space. | A |
| Q4 | When do an identity's records go without a request? | **A.** Once no admission holds and the account is not present, in a daily run. **B.** Only when the account or the operator asks. **C.** When the admission lapses. | A |
| Q5 | What does a forget do with the statement number and a guest's record while the account is present? | **A.** Keeps them, and names the spaces that hold them. **B.** Deletes them at once. | A |
| Q6 | What happens to the account's changes, entries and certificates in spaces it shares? | **A.** They stay for as long as the space; they go with the space's deletion or retention. **B.** The certificate is blanked in the membership row only. **C.** The relay rewrites the log without them. | A |
| Q7 | What does a restore do with forgotten identities? | **A.** A list of them for 35 days, which the restore forgets again. **B.** Nothing. **C.** The list, kept for good. | A |
| Q8 | How does the relay find the account's members? | **A.** The identity on each membership row, and an index by identity. **B.** A scan of every membership row per request. **C.** The SDK names them. | A |
| Q9 | What does a forget do with connection records the operator keeps? | **A.** Keeps them for the operator's period, and names them. **B.** Deletes them. | A |
| Q10 | How do the requests travel? | **A.** Two new requests on the member's connection, `account-export` in pages and `forget-account`, with the answers `account-export` and `forgotten`, and no new error code: `rate_limited` also answers an identity's limit on exports. **B.** An HTTP endpoint beside the WebSocket. **C.** One request that exports and forgets. | A |
| Q11 | In what form does the export travel? | **A.** CBOR items in pages, which the SDK turns into one JSON document. **B.** JSON on the wire. | A |
| Q12 | Does the export list the connection records the operator keeps after a connection ended? | **A.** No: it names the operator's period, and no read returns an ended record, as NOC-532 decided. **B.** Yes, through a new read of ended records for the export and the operator tool, which departs from NOC-532. | A |

The public names in [What changes for developers](#what-changes-for-developers), and the names of the messages and of the item kinds, go to the owner with this RFC.

## Agreement with GENESIS.md

- **The relay never reads content.** Both requests carry a certificate, and both answers ids, sizes and times. No key, no frame and no sealed byte crosses in either.
- **Every copy converges.** A forget deletes nothing a member folds: it keeps every change and every entry of a space that outlives the account, and that is why it keeps them.
- **Data privacy in the DNA.** A person gets what the relay keeps about their account, and its deletion, without the operator searching by hand, and the identity records go on their own once the account has left.
- **Say plainly what it does not do.** [What this does not do](#what-this-does-not-do) names each limit, and `forgotten` names each item kept, with its reason.
- **A developer doesn't need to care about keys.** The SDK sends the certificate it already holds; the app handles a document and a list.
- **What must come back to the owner.** The messages, the export's format, the index and the list of forgotten identities are wire and on-disk format; the index, its backfill and the S3 objects write to AWS; and the calls are public names. Each waits for the owner's decision on this RFC.

## Follow-up tickets

This RFC changes no other RFC and no code. Once the owner decides, it leads to these tickets:

1. **The decided RFCs.** RFC 0007 gains the two requests, their answers, the backend's new calls, the index and the restore step; RFC 0015 says how long an admission record lasts and that the operator tool deletes one; RFC 0019 names a forget among what deletes a mailbox record; RFC 0009 gains the calls under the names the owner decides.
2. **The export format.** Each item kind's fields as keys, with test vectors.
3. **The relay core and the SQLite backend.** The certificate check, the export in pages, the forget, the daily run, the list of forgotten identities and the restore step, with the conformance suite.
4. **The AWS backend.** The attribute, the `by_identity` index and its backfill, the daily run in the hourly sweep, and `forgotten/` in S3. It writes to AWS, so its deploy waits for the owner.
5. **The operator tool.** `ncdb-relay account export` and `ncdb-relay account forget`, and a section of [Deploying the relay to AWS](../relay-deploy.md) on answering a person's request.
6. **Both SDKs.** The two calls, the JSON document and the notice.
7. **The data sheet.** [What a relay keeps](../relay-data-sheet.md) drops the two questions this RFC answers, and says how each item is exported and deleted.

## How it is tested

- **The relay's conformance suite,** on SQLite and on the AWS emulator: an export of an account with devices, an agent and a sub-agent in several spaces lists each item of [What a relay keeps about one account](#what-a-relay-keeps-about-one-account) and nothing of another account; a certificate of another account, of an agent, or with a lower statement number gets `not_allowed`; a forget deletes the identity records it names and keeps the others with their reasons; after the account leaves its last space, the daily run on a clock the test controls deletes the rest; a genesis concurrent with a forget never leaves an account present without its statement number.
- **A canary test:** after a forget and the daily run, no table, row or S3 key holds the identity, apart from the membership rows of spaces it shares and the `forgotten/` object.
- **A restore test:** a restore from before a forget brings the admission back, and the restore step deletes it again before the relay serves.
- **SDK tests** in both SDKs for the calls, the refusal on an agent and the notice.

## How this RFC relates to the others

It answers, for one account, what [RFC 0007](0007-relay.md#what-the-relay-sees) lists the relay as seeing and keeping, and the two questions the [data sheet](../relay-data-sheet.md#where-the-rfcs-say-nothing-yet) leaves to NOC-526. It reads the account's identity as [RFC 0010](0010-accounts.md#the-accounts-identity) and [RFC 0015](0015-relay-admission.md#the-accounts-identity) define it, checks a device as [RFC 0019](0019-pairing-through-the-relay.md#who-reads-and-who-posts) does for the pairing mailbox, and keeps what [RFC 0008](0008-membership.md)'s fold needs. It leaves how long a space's log is kept to NOC-533, whether a synced space can be deleted to the owner (NOC-772), and a receipt of an erasure to NOC-770.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0021` lists each decision whose topics name `rfc-0021`, with its date and its file.
