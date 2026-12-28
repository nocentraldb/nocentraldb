# RFC 0010: Accounts

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-107

This RFC defines accounts: the account key and where it lives, the recovery key that is the account's identity, the recovery code, how a device or an agent joins an account, how the accounts that each database draws today are linked into one, what happens when a device is lost, and what a member certificate signed by an account means for membership. It turns the sketch in [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key) into a design, so that a person's devices can be linked before the first release, as the owner asked when deciding that each database draws its own account key for now (NOC-95, 2026-11-10).

It builds on [RFC 0003](0003-keys-and-cryptography.md), which defines the account key, and on [RFC 0008](0008-membership.md), which places certificates in membership entries; [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0010: Accounts](https://github.com/nocentraldb/nocentraldb/discussions/154), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built: the account key and its statement, the recovery code, pairing a device or an agent, recovering an account, removing a lost device, the account space, and linking a database's own account. Not built: linking an agent's own account, and the space-key backup, which came after 0.1. The space status that says losing this device loses the space, `onlyMember`, came after 0.1.

**Out of scope.** How a work order is claimed and signed off, beyond naming the account key as the key that signs (a later RFC on work orders). Passkeys and how the browser unlocks its keys (RFC 0003 leaves them out). Accounts shared by several people, such as an organisation with many administrators, beyond what one account with several devices gives. Deleting a space. A directory that finds an account by name or address: there is none, and people compare fingerprints.

## Summary

| Question | Answer |
| --- | --- |
| What is an account? | A key pair that answers for members: it signs the certificates of its devices and agents, and the sign-off of an erasure. It is not a login, and no server holds it. |
| Where does the account key live? | On every device of the account, in the platform keystore next to the member key, as RFC 0003 decided. Never on an agent, never at the relay. |
| What is the account's identity? | A recovery key that only the recovery code holds. It signs a statement naming the current account key, so a lost device is answered with a new account key. |
| What is the recovery code? | Twelve words that hold 128 random bits; the recovery key derives from them. |
| What does it restore? | The account, and the spaces the app opted into a space-key backup, which the new device reads; an admin of each space adds it to write again. |
| How does a device join? | Two codes: the new device shows its invitation, a device of the account reads it, the person confirms, and the answer carries the certificate and the sealed account key back. |
| How are per-database accounts linked? | A database with its own account pairs like a new device; both account keys sign a link; the old key is deleted; memberships already written keep their certificate. |
| What does a certificate mean for RFC 0008? | Who answers for a member. It is checked once, when the member enters a space, and gives no right of its own. |

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Member, member key, member id | As in RFC 0003 and RFC 0008: a device, an agent or a sub-agent, its two key pairs, and the id that covers both public keys. |
| Account | Whatever answers for a set of members: a recovery key, and the account key it names. |
| Account key | The Ed25519 signing key that signs member certificates and erasure sign-offs (RFC 0003). |
| Recovery key | The account's identity: an Ed25519 key derived from the recovery code, held by no device, that names the current account key. |
| Account key statement | The recovery key's signature on "the account key is K, number n". |
| Recovery code | What the person keeps on paper or in a password manager to recover the account when every device is lost. |
| Device | A member of kind 1 in its certificate: an app's database on a phone, a laptop or in a browser, run by a person. |
| Agent | A member of kind 2: software that runs for an account. It never holds the account key. |
| Pairing | Adding a device or an agent to an account: it receives a certificate, and a device also receives the account key. |
| Account space | An ordinary space whose members are the account's devices, holding the account's own objects. |
| Per-database account | The account key each database drew for itself on first open before this RFC was built ([RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)). |
| Linking | Turning a per-database account into a part of another account. |
| Fingerprint | A short, readable digest of the account's identity, which people compare once. |
| Space-key backup | A backup of a space's keys at the relay, sealed under the backup key, for a space the app opted in. |
| Backup key | A key pair derived from the recovery code with a memory-hard derivation, whose public half reaches the account's devices through the account space. |

## Where things stand today

- [RFC 0003](0003-keys-and-cryptography.md#the-account-key) defines the account key and decides where it lives: on every device of the account, plus a recovery code the person keeps. It defines the member certificate's bytes ([Member certificate](0003-keys-and-cryptography.md#member-certificate)) and leaves revoking a certificate to this RFC ([Not defined here](0003-keys-and-cryptography.md#not-defined-here)).
- [RFC 0008](0008-membership.md) carries the creator's certificate in the [genesis](0008-membership.md#genesis) and each new member's in its [membership entry](0008-membership.md#membership-entry). One rule reads the account: an erasure is signed off by another account that holds an admin member in the space ([Roles and rights](0008-membership.md#roles-and-rights)).
- [RFC 0007](0007-relay.md) lets members of allowlisted accounts create spaces ([What the relay checks](0007-relay.md#what-the-relay-checks)), and states that the relay sees which members share an account across spaces ([What the relay sees](0007-relay.md#what-the-relay-sees)).
- [RFC 0009](0009-sdk-api.md#accounts-and-devices) names three entry points, `db.account.pair`, `nc.open({ pairing })` and `db.account.removeMember`, and leaves what happens behind them to this RFC.
- Before this RFC was built, each database drew its own account key once and kept it next to its member key, in the same keystore or, for a headless agent, the same key file; an `agent()` option marked the member as an agent ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key) and ["The account key"](0003-keys-and-cryptography.md#the-account-key); [RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)). So a person's laptop and phone were two accounts, and an agent an account of its own. RFC 0003 asks this RFC to accept the members certified this way, for example by letting a later pairing vouch for them. [Linking accounts drawn per database](#linking-accounts-drawn-per-database) does that.

## The account key and where it lives

The account key is an Ed25519 key pair, as RFC 0003 defines it. It is drawn on the account's first device when the account is created: the first open of a database that is neither paired nor recovered.

**Where it lives** was decided in RFC 0003: on every device of the account ([RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)). The SDK keeps it where it keeps the member key, in the platform keystore, and never hands its bytes to the app ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)). In the browser, a non-extractable WebCrypto key wraps it in IndexedDB, and a browser that evicts the origin's data takes the account key with it ([RFC 0006, "Durability of a browser copy"](0006-local-view.md#durability-of-a-browser-copy)). The recovery code is then the way back, as for a lost phone. RFC 0003 did not take the other two places it weighed: an account key derived from a passkey, and an account key only on designated admin devices, which may come back later as an option for organisations.

**Who never holds it.** An agent or a sub-agent never holds the account key, following RFC 0003, whose holders are "the account's devices" and which keeps the account key from a parent agent ([Sub-agents get an ad-hoc space](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)). An agent holds only the certificate its account signed for it on a device. The relay never holds it either: an account at the relay, with a password that unlocks an account key held there, would let the relay or a backup of it hold a key wrapped by a secret people choose, which can be guessed offline, and that breaks the first principle ([GENESIS.md, "Principles, in priority order"](../../factory/GENESIS.md#principles-in-priority-order)). An organisation that runs agents does so under an account whose key lives on the devices of the people who answer for those agents.

**One database is one member** ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives)). Two apps on one laptop are two databases, so two members, and each keeps its own copy of the account key and pairs on its own. Phones and browsers keep apps apart, so letting apps share a keystore entry where a desktop platform allows it would make accounts behave differently by platform, which principle 7 rules out. The cost is that a person pairs each app once.

**What it signs.** Member certificates of the account's devices and agents ([RFC 0003, "Member certificate"](0003-keys-and-cryptography.md#member-certificate)); the sign-off of an erasure; and the link statements of [Linking accounts drawn per database](#linking-accounts-drawn-per-database).

### The account's identity

The account's identity is a **recovery key**, not the account key. The account key lives on every device, so a device that is lost or stolen carries it away. If the account key were the identity, nothing could take it back: a lost phone would sign certificates and erasure sign-offs in the person's name for as long as the account exists, and the only answer would be a new account. The recovery key derives from the recovery code, and no device keeps it. It signs an **account key statement** that names the current account key and a number. The account's fingerprint is the recovery key's, so it stays the same when the account key changes. A lost device is answered by a new account key, with the next number, signed with the recovery key. The cost is that the person needs the recovery code to answer a lost device, and that RFC 0003's certificate and RFC 0008's check change, which costs least before the first release, while no certificate outside development exists.

```text
account key statement (CBOR map, canonical)
├── 1 recovery key     32 bytes, the account's identity, an Ed25519 public key
├── 2 account key      32 bytes, the current account key
├── 3 number           uint: 1 for the first account key, higher with each new one
└── 4 signature        64 bytes: the recovery key signs
                       H("nocentraldb/account-key-statement" || canonical map of keys 1 to 3)
```

The member certificate carries the statement as a new key, so a member checks a chain of two: the statement against the recovery key, then the certificate against the account key it names. The statement is the only new thing that is signed; it follows RFC 0003's rule for every signed input, a context string of its own and a canonical map ([Formats of what keys sign and derive](0003-keys-and-cryptography.md#formats-of-what-keys-sign-and-derive)). RFC 0003's certificate format and RFC 0008's check change with it ([Changes to the decided RFCs](#changes-to-the-decided-rfcs)).

What the higher number does, and where it stops, is in [Losing a device](#losing-a-device).

### The fingerprint

People compare an account's fingerprint once, the way messaging apps compare safety numbers, when an account is new to their device or when they pair a device. It is SHA-256 over the context string `"nocentraldb/account-fingerprint"` and the recovery key, shown as 60 digits in twelve blocks of five: the 32-byte hash is read as one big-endian number and taken modulo 10^60, and the result is written as 60 decimal digits with leading zeros, in twelve blocks of five separated by one space. Both SDKs show the same digits, so a person comparing them on two devices sees no mismatch. For an account whose certificates carry no statement, such as one a database drew before this RFC was built ([Where things stand today](#where-things-stand-today)), both SDKs compute the fingerprint the same way over the account key in place of the recovery key. That compares about 199 bits, and the bias of the modulo is negligible, about 10^-17. Signal's form of safety numbers, five bytes per block taken modulo 100000, would need 60 bytes and so a second hash under its own context string: more to specify, for no practical gain. Digits read aloud the same in every language, and messaging apps have taught people to compare them. The first 16 bytes of the hash in hexadecimal would be harder to read aloud, and words from the recovery code's list would invite people to confuse the fingerprint with the code.

## What a member certificate means for RFC 0008

RFC 0003 defines the certificate's bytes and RFC 0008 where it stands. This is what it means:

1. **It says who answers for a member. It gives no right.** RFC 0008 gives rights only through membership entries. A valid certificate admits nobody: an admin's add does, after its SDK checked the certificate ([RFC 0003, "Sharing a space key with a new member"](0003-keys-and-cryptography.md#sharing-a-space-key-with-a-new-member)). Pairing a device to an account therefore puts it in no space; [Adding a device or an agent to an account](#adding-a-device-or-an-agent-to-an-account) says which spaces it joins and who adds it.
2. **It is checked once, when the member enters a space,** in the genesis that creates the space or in the add that admits the member, and it stays fixed in that entry. The fold never reads it again. Linking two accounts, or a new account key, does not rewrite an entry already written.
3. **One rule of RFC 0008 reads the account:** the sign-off of an erasure, by an account that holds an admin member in the space and is not the performer's account ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)). "Account" there means the account's identity, its recovery key, so a new account key after a lost device does not make a second account ([Changes to the decided RFCs](#changes-to-the-decided-rfcs)). Two accounts of one person still count as two. That holds without per-database accounts too, because anybody can draw a second account at any time: what protects the rule is that an admin made that account's member an admin, not that accounts are people.
4. **A sub-agent answers through its parent.** Its certificate is signed by its parent agent and names the parent's account ([RFC 0008, "What this RFC uses from RFC 0003"](0008-membership.md#what-this-rfc-uses-from-rfc-0003)), so the chain leads from the sub-agent through the parent to the account. Nothing in this RFC changes that.
5. **Its kind is shown, not enforced,** except where RFC 0008 already uses it: an agent added without a role joins as a writer, and `members.list()` shows every member's kind ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)).
6. **There is still no revocation of a certificate.** Removing a member from every space it belongs to stays the revocation, as RFC 0003 and RFC 0008 decided. What this RFC adds is a way to stop new certificates in the account's name after a device is lost: a new account key.
7. **The relay reads it** to apply its rule for who may create a space, whose allowlist names accounts, and so learns which members share an account (see [What the relay learns](#what-the-relay-learns)).

## The recovery code

The recovery code is made when the account is created, on its first device. The SDK hands it to the app once, for the person to write down or store in a password manager, as an object whose string, JSON and debug forms are redacted so that it never reaches a log ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). The app shows the words, and once the person says they stored them, asks for two of them back: `challenge()` names two positions the SDK picked at random, and `confirm(answers)` takes the words the person typed at them, in any letter case and spacing, as recovering does. Only when both match does the device forget the code. A wrong word fails with `invalidValue`, which names its position and never a word, and the code stays (2026-11-23, NOC-502). Forgetting the code cannot be undone, and with one tap a person who never wrote the words down would learn it only once every device is lost. The SDK does not judge where the person stored the words. Not taken: offering the check beside a bare `confirm()` that an app could still call with one tap, and leaving the check to the guides alone. Apps own their screens, so the SDK does not ship its own screen, which would be a user interface on every platform; and the SDK does not store the code in the platform's password manager itself, because that would put it on the devices it is meant to outlive. It is the one way a private key leaves a device that RFC 0003 allows: "the account recovery flow, which a person runs, not an app".

**Its form** is twelve words from the BIP-39 English word list. They encode 128 random bits and a 4-bit checksum. The words are only an encoding: BIP-39's step that stretches the words with PBKDF2 into a wallet seed is not used. The recovery key derives from the 128 bits with HKDF-SHA256 under its own context string, `"nocentraldb/recovery-key"`, as RFC 0003 derives its other subkeys. 128 bits match the strength of Ed25519 itself, twelve words are copied by hand with fewer mistakes than twenty-four words or 26 characters in Crockford's base32, and people recognise the word list. Twenty-four words could encode the 32-byte Ed25519 seed itself, but would only make the code longer to copy for no strength the key has.

**What the device keeps.** The device forgets the recovery code once the person typed two of its words back, and keeps only the recovery key's public half. A stolen device therefore holds no recovery code.

**Recovering.** On a new device, the person enters the code. The SDK derives the recovery key, draws a new account key, signs its statement with the next number, certifies the new device's member key and forgets the recovery key again. The account comes back with its fingerprint unchanged.

**Where it recovers.** A recovery code recovers onto a new database, or onto one that waits to be paired, as when the person opened a new device for pairing and has no device of the account at hand (2026-11-30, NOC-710). A database waiting to be paired holds no account, no account key and no space, so the SDK drops the member key it drew for the pairing, recovers the account onto that database under a new member key, and the database's origin reads `recovered`. A pairing answer that arrives later for the dropped member key fails with `invalidCertificate` and changes nothing, and a pairing request that database left at the relay ([RFC 0019](0019-pairing-through-the-relay.md)) expires unused. A waiting database that a device of the account has already added to spaces refuses the code with `invalidValue` and stays as it was, because the dropped member key would stay a member of those spaces that nobody runs; the person completes its pairing instead (2026-12-01, NOC-715). A database that holds an account refuses the code with `invalidValue` and stays untouched, so a recovery code never replaces an account's keys without a word. Not taken: deleting the waiting database first and recovering onto a new one under the same name, which needs a call that deletes a database and makes two calls of the person's one step, and recovering under a second name, which leaves the waiting database in storage for good.

**The number of a recovered account key** is the larger of two values: one more than the highest number the device has learned, and the current time in Unix seconds (2026-11-12, NOC-285). A device that recovers from the code alone is a member of nothing, so it cannot learn the account's current number, and a number that is too low would lose to the statement before it and leave a lost device's account key valid. The time is above every number an honest flow signed before, needs no network, and later renewals count on from it; only the recovery key signs a statement, so a thief cannot raise the number. The cost is that numbers jump, from 1 or 2 to about 1.8 billion, which the statement's 8-byte number holds. Reading the account's statements before recovering was not taken: the recovering device is not yet a member of the account space, and possibly of no space at all.

**Databases that exist today.** A database whose key record is still format 1 ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)) holds an account key and no recovery key. On its next ordinary open, the SDK creates a recovery code and statement number 1 for the account key it holds, hands the code to the app as on a new account, and keeps the record as format 2 (2026-11-12, NOC-285). From then on, its certificates carry the statement in the spaces it joins; entries already written stay as written.

**What it restores** is the account, and the spaces the app opted into a [space-key backup](#backing-up-a-spaces-keys). The new device is a member of nothing yet. It reads each backed-up space again from the code alone, and writes there again once an admin of the space adds it. Any other space comes back when another member of it, a device of another person's account or an agent, adds the new device. A space whose every member is lost and that has no backup stays unreadable, because the relay holds only ciphertext and nobody holds a key to it. The SDK says so where it matters: when this device is a space's only member, the space's status says that losing this device loses the space (`onlyMember`, [RFC 0009, "Sync and status"](0009-sdk-api.md#sync-and-status)), and `backedUp` says when a backup keeps it readable. An app that must not lose a space adds a second member to it, another person or an agent, or opts it into a backup. A recovery member derived from the code, added as a reader to every space the account administers, was not taken: it would put a member nobody runs into every member list, and a leaked code would read every space, not only those the app chose. Splitting the code among other people, social recovery, is more for people to manage and to explain; it can come later on top of a recovery key.

**Losing the code.** While a device of the account remains, the person can still use the account, but nobody can make a new account key, so the account can no longer be answered after a lost device; the person makes a new account and links the old one into it. A new recovery code for the same account is not possible without the old one, because the old one is the identity.

## Adding a device or an agent to an account

Pairing uses two codes and no server. It reuses RFC 0009's invitation as the first code:

```ts
// 1. On the new device, a database opened for pairing shows its invitation:
const db = await nc.open({ model, lock, pairing: "request" });
const invitation = await db.invitation();      // public: member id, public keys, kind; no certificate yet
// The app shows it as a QR code (a device) or as text (an agent in a terminal).

// 2. On a device of the account, after the person scanned it and confirmed:
const answer = await db.account.pair({ kind: "device", invitation });
// The app shows the answer as a QR code or text.

// For an agent, the same call names the spaces it works in, each with a role:
const paired = await db.account.pair({ kind: "agent", invitation, spaces: [{ space: project.id, role: "writer" }] });

// 3. Back on the new device:
await db.account.completePairing(answer);       // certificate, and for a device the account key
```

RFC 0009 named `db.account.pair` and `nc.open({ pairing })` and left the rest to this RFC, which names the others. Linking uses the same calls, because linking is pairing a database that already has data, so one flow and one set of names covers both, without a separate `db.account.link`. `nc.open({ model, lock, recover: words })` recovers an account on a new device, or on one opened for pairing.

What happens underneath:

1. **The new device** draws its member key, as on every first open, and shows its invitation without a certificate: version 2 of [RFC 0003's invitation](0003-keys-and-cryptography.md#invitation), which only pairing accepts (2026-11-12, NOC-285). Nothing in it is secret.
2. **The device of the account** reads it, and the person confirms on that device that this is their new device or their agent. A device is confirmed only by a scanned code, which proves the two devices are side by side, by a full fingerprint compared on both screens, or, through the pairing mailbox without a scan, by the two fingerprint words the person types at positions the account's device drew after the request was posted ([RFC 0019, "What the person checks"](0019-pairing-through-the-relay.md#what-the-person-checks)), because the answer carries the account key: a swapped invitation would hand the account to an attacker. A member waiting to be paired has no account yet, so its invitation's fingerprint is the member's own: SHA-256 over the context string `"nocentraldb/member-fingerprint"` and its member id, shown as 60 digits in twelve blocks of five, as the [account fingerprint](#the-fingerprint) is (2026-11-13, NOC-288). A context string of its own keeps it from ever equalling an account's, which the person compares the same way. `Invitation::fingerprint()` returns it for a version 2 invitation, and the account's recovery-key fingerprint for a certified one. An agent may be paired through any channel the person trusts, such as text copied from the agent's terminal, because it receives no account key, only a certificate, which a person can remove again. A short code shown on both screens does not confirm a device.
3. **The answer** carries the certificate the account key signed, and the account key statement. For a device, it also carries the account key, sealed with HPKE to the new device's agreement key, the same construction as RFC 0003's [key envelope](0003-keys-and-cryptography.md#key-envelope) under its own `info` label, `"nocentraldb/account-key"`. A camera that films the answer learns nothing it can open.
4. **The new device** checks the certificate against its own member id, opens the account key, and is a device of the account. Through the [account space](#the-account-space), it learns the account's other devices and spaces.

On pairing, the account key passes neither through the relay nor through the account space: it travels once, sealed, from one device to the other. Pairing works in island mode, because the two codes need no network, and the relay learns nothing of it. The cost is two scans, or two copy-pastes for an agent. One code and a mailbox at the relay for the rest would need a new request in RFC 0007 and tell the relay when pairings happen; a short code typed on the new device, with a password-authenticated key exchange (PAKE) through such a mailbox, would also need a PAKE crate whose audit we would first have to establish.

**Which spaces a new device joins.** The account's devices follow each other into every space one of them administers, for the account's whole life. Whenever a device of the account is an admin of a space and another device of the account was never a member of it, the admin device's SDK adds the other device, with the role the account's devices hold there: when it pairs a new device, when it creates a space, when someone adds it to a space as an admin, and for a space an earlier pairing missed, such as one whose admin device was offline. It needs no invitation and no fingerprint check: the other device's key and certificate are already in the [account space](#the-account-space), whose members are the account's devices, and the account is its own. The admin device certifies the other device afresh under the account's current account key, as pairing does, so a device certified before the account key was renewed keeps following. A person expects their new phone, and each space they create on any device, to show on every device, so the app does not add devices space by space. Pairing returns one notice per space it added the new device to, because it changes who can read ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). An add at any other time returns no notice, since no call of the app is running then; the added device is an ordinary member, which `members.list()` shows. A device that an admin removed from a space, or that left it, is not added again: it stays out until someone adds it. Where no device of the account is an admin, the SDK lists the spaces at pairing, and the app asks those spaces' admins with the new device's invitation, which their SDK accepts without a fingerprint check, because the account is known to it. Other admins' SDKs do not admit a certified device of a known account on their own: that would let a certificate admit a member without any admin deciding, which RFC 0008 never allows. An agent joins no space automatically: it is no member of the account space, and it gets the spaces its task needs and no more. A new device writes its own records into the account space once that space reaches it, which can come after an app space's data is readable, since the relay announces each space it was added to on its own (2026-12-24, NOC-1043).

**Which spaces an agent joins.** An agent joins only the spaces the person chose for it when pairing it, and the device that pairs it adds it to them in the same call, from the invitation it already holds (2026-12-12, NOC-925). `pair` takes the spaces, each with a role, writes in each the membership entry and the key envelope that `members.add` writes, with the certificate it has just signed, and only then returns the answer, as for a device. Pairing with one scan through the relay checks the chosen spaces before it sends the answer and adds the agent to them once the relay took it, as it adds a device ([RFC 0019, "In the SDK"](0019-pairing-through-the-relay.md#in-the-sdk)). The person gives an agent its spaces in one step, and nobody carries its invitation to an admin a second time. An agent still never holds the account key and never joins a space by itself: each add is an admin's, written by the device that pairs it, as RFC 0008 requires, and a space nobody chose stays closed to it. A role left out makes the agent a writer, as with `members.add`. Every chosen space must be one this device holds and administers: a space where it is no admin refuses the whole pairing with `notAllowed`, and a space it does not hold, the account space, or a space named twice with `invalidValue`, before anything is added or answered (2026-12-13, NOC-929). With no spaces named, the agent joins none, and an admin adds it later with `members.add`, as before. Only an agent's pairing names spaces: a device joins the spaces the paragraph above gives it, and a device's pairing that names spaces fails with `invalidValue` (2026-12-13, NOC-929). An agent paired through a channel that is not the person's own, with its invitation swapped on the way, reads the chosen spaces' whole history as soon as the add reaches the relay; removing it stops what it reads next, not what it has read. That is the risk an invitation copied to an admin for `members.add` always carried, now in one step, and an agent is paired, as before, through any channel the person trusts (2026-12-13, NOC-929).

**Pairing the same member again.** A pairing's answer can be lost on its way to the new device, when a connection drops or the new device restarts. The person then pairs again with the same invitation. A space where the invitation's member already is a member, with a certificate of this account, counts as done. `pair` adds the member to every space it is still missing from, such as after an earlier pairing stopped partway, and returns a fresh answer, which completes the pairing as the first would have. A pairing stops partway when one of its adds fails, such as the third of five spaces chosen for an agent: the call fails and returns no answer, the spaces added before it stay, and pairing again with the same invitation adds the rest. For an agent, a chosen space counts as done only where the member already holds the role chosen for it; where it holds another, `pair` refuses with `alreadyMember` before anything is added, so a retry never changes a role without a word, and the app changes it with `members.setRole` (2026-12-13, NOC-929). A member that another account certified is still refused with `alreadyMember`, as before. Two options were not taken for `pair`: answering first and adding afterwards, which leaves a device that holds the account key in no space when the add is lost, and nothing notices; and leaving `db.account.removeMember` as the only way out, which needs the recovery code and renews the account key for a dropped connection. Pairing through the relay answers first and adds afterwards, with one scan and through the mailbox's `accept` without a scan ([RFC 0019, "In the SDK"](0019-pairing-through-the-relay.md#in-the-sdk)): there the relay takes the answer only while the new device waits, or only from the device whose challenge it took, so a device scanned by mistake is added nowhere, and a new device whose request this device's challenge did not reach is added nowhere either. An add that fails is tried again inside the call. With one scan, one that still fails makes the call fail, so the app notices and pairs again with `pair`, without asking the person. Through the mailbox, the app holds no invitation to pair with: before it sends the answer, the device keeps the add, and once the relay took the answer, it tries the add again on its next open and its next connection to the relay, without asking the person, until it succeeds, and then forgets it.

### The pairing answer

The answer travels as text, as the invitation does: the prefix `ncdb-pair-1:` followed by base64url, without padding, of the bytes below, which a QR code or a copy-paste carries (2026-11-12, NOC-273). It is a fixed layout, as [RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation) is, for the same reasons: compact enough for a QR code and one way to write each answer.

| Offset | Length | Field | Bytes |
| --- | --- | --- | --- |
| 0 | 1 | version | `1` |
| 1 | 1 | kind | key 3 of the certificate: `1` device or `2` agent |
| 2 | 32 | account key | key 1 of the certificate |
| 34 | 64 | certificate signature | key 5 of the certificate |
| 98 | 32 | recovery key | key 1 of the account key statement |
| 130 | 8 | number | key 3 of the statement, big-endian, at least 1 |
| 138 | 64 | statement signature | key 4 of the statement |
| 202 | 1 | sealed key | `0` for an agent; `1` for a device, and the two fields below follow |
| 203 | 32 | HPKE encapsulated key | the sender's ephemeral X25519 public key |
| 235 | 48 | sealed account key | the 32-byte Ed25519 seed of the account key and the 16-byte tag, sealed as [RFC 0003, "Pairing answer"](0003-keys-and-cryptography.md#pairing-answer) says |
| then | 1 | link | `0`, or `1` when the invitation carried another account's certificate, and the field below follows |
| then | 64 | link signature | the account key's half of the [link statement](#the-link-statement) |

A device's answer is 284 bytes and an agent's 204, 64 more each with a link: about 391 and 284 characters as text, 476 and 370 with a link. The new device rebuilds the rest: its member id, which is key 2 of the certificate, from its own keys, and the statement's key 2 from the certificate's key 1. It refuses the text with `invalidValue`, and reads nothing from it, when the prefix is not `ncdb-pair-1:`, the rest is not unpadded base64url, the version is not one it knows, the kind is not `1` or `2`, the sealed key byte does not match the kind, the number is 0, or the length is not the one the bytes give. Completing the pairing then checks the certificate against its own member id and the statement against the recovery key, and refuses one that does not hold with `invalidCertificate`. A CBOR map was not taken, as for the invitation: the certificate's own map would carry its keys a second time, and the text needs a prefix anyway. Nor was an answer without the statement, which the device would have to fetch from somewhere before its certificate means anything.

### The account space

The account's devices need objects they share: which devices and agents the account certified, which spaces each device belongs to, which accounts are linked into it, and the account key statements. They live in an **account space**: an ordinary space under RFC 0008, created by the account's first device, whose members are the account's devices, each an admin. Its model is one the SDK ships. It needs no new format: its genesis, its adds and its key envelopes are RFC 0008's, and its objects are sealed content the relay cannot read. With no shared record, each device would know only what it did itself: `removeMember` could not find the spaces of a lost device it is not in, and a new device could not learn which spaces to ask for. The cost is that the relay sees one more space per account and when devices join it.

**When it is created, and which one it is.** The account's first device creates the account space with the first app space it creates, not when the database opens (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-a-device-creates-the-account-space-with-its-first-app-space.md)). A relay lets only an account it admits create spaces ([RFC 0007](0007-relay.md)), so an account space created at open would be refused for good on a relay that admits the account only later; the first app space shows that the relay admits the account, and a fresh database holds no change before the app writes one. A device that joins an account another device created, by pairing, creates none. A database that keeps a link statement ([The link statement](#the-link-statement)) creates no account space either, also after a reopen: by the time the relay holds the statement, the database holds the person's account space (NOC-311; [decision](../../factory/decisions/2026-11-13-NOC-311-a-linked-database-creates-no-account-space-while-it-keeps-its-link.md)). A device paired without a link of its own keeps that it joined an account in a table `joined` beside its log, no part of the view, so that a rebuild never drops it and a reopen before the account space reaches the device does not create a second one; it writes the row before it saves its key record, deletes it if that save fails, and deletes it once it holds the account space. A recovered device writes no such row, since it may have to create the account space again when no device of the account is left, and an agent writes none, since it keeps no account space (NOC-312 C3; [decision](../../factory/decisions/2026-11-14-NOC-311-a-paired-device-keeps-that-it-joined-beside-its-log.md)). A database linked into the person's account may also hold the account space its own account created before the link. Its account space is the one whose genesis creator's certificate names the database's current account, by fingerprint, so that a new account key keeps the same account space; while the copy holds none, it has none (NOC-310; [decision](../../factory/decisions/2026-11-13-NOC-310-the-account-space-is-the-current-accounts.md)). The creator is the first member by seniority, which a removal keeps. Until the person's account space arrives, the device writes nothing into an account space, and the old one stays as it is, like any space from before the link. Creating the account space when the database opens, which a relay that admits listed accounts refuses for every account it does not list, was not taken. Nor were a new value of the key record's account byte or a key record format 3 to remember a pairing, which change [RFC 0003](0003-keys-and-cryptography.md)'s open format and leave a database an older SDK no longer opens; choosing the account space by its members, which an add could change; and deleting or leaving the old account space, which would drop records other devices may still read.

**How the database came to its account.** An app seeds its first data, such as its own spaces and default records, only on the database that created the account; a paired device waits for sync instead. The SDK says which one this database is as `db.account.origin`, `Account::origin()` in Rust: `"created"`, `"paired"` or `"recovered"`, read-only ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices); 2026-11-29, NOC-586). The `joined` row cannot say it: it goes once the account space arrives, and a recovered device writes none. So the database keeps a second note beside its log, the table `origin`, with at most one row that holds one of the three names. Like `joined`, it is no part of the view, so a rebuild or a refold never drops it, and it stays on the device: no change, the relay or another member sees it. Unlike `joined`, nothing deletes it. The open that draws the account writes `created`, an agent's that draws its own account too; the open that recovers the account writes `recovered`; completing a pairing writes `paired`, before the key record is saved, and puts back what it held if that save fails, as for `joined`. A linked database reads `paired` from then on: its pairing rewrites the `created` it held, since the account it is in now is the person's, which another device created (2026-11-29, NOC-682). A database waiting to be paired holds no account and no note, so `origin` is `null` until its pairing completes, as `identity` is; so is a sub-agent's, which holds no account (2026-11-29, NOC-682). A database from before the table works its origin out once, at its first open after it, and writes the note then: `paired` if it keeps the `joined` row, or if its account space's genesis creator is another member, and `created` otherwise (2026-11-29, NOC-682). That reads the copy as it stands, so it is wrong where the copy does not show it: a device recovered before the table reads `created`, or `paired` when another device made the account space; a paired device that holds neither the `joined` row nor the account space reads `created`, as does an agent paired before the table, since an agent keeps no account space; and a linked database whose person's account space has not reached it reads `created`. A database whose process stops between saving the key record of a new account and writing the note is read the same way at its next open. A new value of the key record's account byte, or a key record format 3, was not taken for the note, for the reason given above for `joined`; nor was `joined` alone, which says nothing of recovery, or no note at all, which leaves the app to infer it from an unconfirmed recovery code.

**Its model** is one the SDK ships, with its own `model.lock.json` and a `model.id` of its own that every account space's genesis names, so the account spaces of different apps and versions are one space for one account (2026-11-12, NOC-273). Its collections, each object sealed as any content is:

| Collection | Fields | What an object is |
| --- | --- | --- |
| `members` | `memberId` (string, 64 hex digits), `kind` (choice: `device`, `agent`), `removed` (boolean) | A device or an agent the account certified. |
| `memberships` | `member` (link to `members`), `space` (string, 32 hex digits), `role` (choice: `reader`, `writer`, `admin`) | That a member of the account belongs to a space, with its role, which each device writes when it joins or leaves one. |
| `links` | `account` (string, 64 hex digits, the old account key), `statement` (string, base64url of the [link statement](#the-link-statement)) | An account drawn per database that is part of this one. |
| `statements` | `number` (int), `statement` (string, base64url of the canonical [account key statement](0003-keys-and-cryptography.md#account-key-statement)) | Each account key statement of the account. |
| `wrappedKeys` | `member` (link to `members`), `number` (int), `sealed` (string, base64url of the HPKE encapsulated key and the sealed seed) | A new account key, sealed to one device as a pairing answer seals it. |

Ids and sealed bytes are strings because RFC 0005 has no field type for bytes. Each device keeps its own records current and must find them again in any copy, also one it reopens or pulls fresh, so a record's object id derives from what it records: a member record's id is the first 16 bytes of SHA-256 of `"nocentraldb/account-member"` and the member id, and a membership record's, of `"nocentraldb/account-membership"`, the member id and the space id. A device that leaves a space deletes its record, and restores the same object when it joins again. The model has one index per collection, through which the SDK reads the records: `byMemberId` on `members`, `bySpace` on `memberships`, `byAccount` on `links`, and `byNumber` on `statements` and on `wrappedKeys` (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-account-space-records-have-ids-derived-from-what-they-record.md)). Random ids with a lookup by field were not taken: every write would need the index to answer "is my record there", and two writes racing on a device could leave two records for one membership.

The database folds the account space by this model and the app's spaces by the app's: the view holds the tables of both, under names an app cannot declare, since a collection name that starts with `$` is reserved for the core ([RFC 0005, "Names"](0005-schema-and-model-lock.md#names)). The account space's collections are `$members`, `$memberships`, `$links`, `$statements` and `$wrappedKeys` in the view, the model's own names with `$` in front; its changes name them without the `$`, which the core adds only where a space's genesis names the shipped model (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-the-view-holds-the-shipped-account-model-under-dollar-names.md)). The account space's genesis names the shipped `model.id`, which the database accepts beside the lock's. The app reads the account space only through `db.account()`. Through it, an app lists the account's spaces with `db.account.spaces()`, `db.account().spaces()` in Rust: each app space that a membership record of one of the account's devices names, with `held` when this device holds it, and `caughtUp` when the account space has caught up with the relay, so that a new device can wait until it holds every space the account's devices recorded (2026-12-28, NOC-1048; [decision](../../factory/decisions/2026-12-28-NOC-1048-db-account-spaces-lists-the-account-s-spaces-with-held-and-caughtup.md)). Two other ways were not taken: merging the account collections into the app's own model, which would give every app a different account model, so the devices of two apps could not share one account space; and keeping the account's records outside the view, in tables of the SDK's own, which would be a second fold to build and test.

Its content never holds the account key or the recovery code in a form its members can read. Content is sealed under the space key, so every device that joins later would walk the key chain back ([RFC 0003, "Sharing a space key with a new member"](0003-keys-and-cryptography.md#sharing-a-space-key-with-a-new-member)) and read every account key the account ever had, and an append-only log never forgets one. When a new account key must reach the remaining devices ([Losing a device](#losing-a-device)), the account space carries it wrapped with HPKE to each device's agreement key, as a key envelope wraps a space key, so that only that device opens it.

## Linking accounts drawn per database

Before this RFC was built, each database had an account of its own ([RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)), and each such account has exactly one member. Linking makes a per-database account part of another account, the one whose recovery code the person keeps.

1. **The database with the old account pairs** with a device of the account it joins, as a new device does, with the same two codes. Its member key and member id stay what they are: the member id covers the public keys, not the certificate ([RFC 0002, "Author and author sequence"](0002-change-and-log-format.md#author-and-author-sequence)).
2. **Both account keys sign a link statement**, "account X is part of account Y", which the account space keeps. The old key's signature shows that the holder of X agreed; nobody else can link X into their account.
3. **The old account key is deleted** from the database's keystore or key file. Nobody can make a new certificate in the old account's name. An agent that drew its own account key keeps none: after linking, it holds an agent certificate of the account it joined, as any agent does.
4. **New spaces and new adds use the new certificate.**

### The link statement

```text
link statement (CBOR map, canonical)
├── 1 old account key       32 bytes, the per-database account's key
├── 2 recovery key          32 bytes, the identity of the account it joins
├── 3 old key signature     64 bytes: the old account key signs
│                           H("nocentraldb/account-link" || canonical map of keys 1 and 2)
├── 4 statement             map, the account key statement that names key 5's signer
└── 5 account key signature 64 bytes: the account key that key 4 names signs the same input
```

Both keys sign the same input under the context string `"nocentraldb/account-link"`, so neither signature can pass as any other signature of either key (2026-11-12, NOC-273). The account key's half travels in the [pairing answer](#the-pairing-answer), signed by the device that pairs; the old key's half is signed by the joining database when it completes the pairing, just before it deletes the old key. Because the old key is then gone, the whole statement must not be lost before the account space holds it: the joining device keeps it in a store beside its log, written in the same step that completes the pairing, and forgets it only once the relay has confirmed the change that wrote it into the account space's `links` (2026-11-13, NOC-291). A store beside the log, not in the view, so that rebuilding the view never drops it. A device writes the whole statement into the account space once it holds it, which is after a device of the account has added it. **An agent that has an account of its own is not linked in v1** (2026-11-13, NOC-291): an agent carries no account space and no store of its own, so where its invitations would keep the link statement is a later design; pairing an agent that has its own account is refused until then. A member checks the statement against the recovery key, through key 4, and against the old account key. One signature by the old key alone was not taken: then anybody could claim another account as theirs. Nor was a link statement for devices only, with an agent's old account simply retired: other members would then show an agent's old memberships as an unknown account.

**Memberships already written** keep the old certificate, because RFC 0008's entries are fixed (see [What a member certificate means for RFC 0008](#what-a-member-certificate-means-for-rfc-0008)). They stay as written: the person's own SDK shows them as one account through the link statement, with `linked_to` next to the old fingerprint in `members.list()` ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)). **Other accounts' members do not learn a link in v1** (2026-11-13, NOC-307 B3): they show the old fingerprint as an account of its own, which is no weaker than a second account drawn on purpose. How a link reaches them is later work (NOC-308): the person's own admin devices writing the link statements into the app spaces they administer is the design to look at first. An invitation that carries its account's link statements was not taken: each one adds about 320 bytes, so an invitation and its QR code grow with every link, and a layout readers already know is hard to take back. This is local display only: the fold and the relay keep counting the old account as an account of its own, for the sign-off of an erasure and for the allowlist of who may create a space on a relay. That limit, two accounts in the fold for one person, is no weaker than what anybody can do by drawing a second account. Leaving them as written costs no rotation and changes no format. To re-add each such member with the new certificate, where the account administers the space, would cost one rotation per space, and a new membership action that replaces a member's certificate would change RFC 0008's control bodies.

Linking needs the old database. A per-database account whose database is gone cannot be linked, and its memberships stay as they are.

## Losing a device

`db.account.removeMember(memberId, { recover })`, with the recovery code, run on another device of the account ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)):

1. Removes the lost member from every space where a device of the account is an admin, which rotates each space key ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)), and from the account space. The account space says which spaces those are, including ones the running device is not in, which it lists for the app.
2. Lists the spaces where the lost member is a member and no device of the account is an admin, so the app can ask their admins to remove it.
3. Asks for the recovery code, draws a new account key with the next number, and hands it to each remaining device through the account space, wrapped to that device's agreement key as a pairing answer is (see [The account space](#the-account-space)). Each remaining device receives a new certificate.

**What the higher number does.** An honest member's SDK that holds statement n refuses to write an add for a certificate under an older statement, and refuses an erasure sign-off by an older account key. For an add, it holds statement n when any of its spaces holds it, in a certificate or a statement entry, or when it is its own account's statement, so a statement it learnt in one space also refuses the add into another (2026-12-14, NOC-977). A certificate that carries no statement of its own is refused the same way when a statement the device holds names its account key and another statement it holds for the same recovery key has a higher number (2026-12-14, NOC-978). The SDK checks it before it writes, and once a member carries statement n into a space with RFC 0008's [account key statement entry](0008-membership.md#account-key-statement-entry), the fold refuses it too: an add or a sign-off under the older account key is not valid when written there, and an add that did not see the entry loses to it (2026-11-11, NOC-187). The SDK of a device of the account writes the entry into every space where the account has a member and the space does not yet hold that number; any member may carry it. A member that has not yet learnt statement n still accepts the old key, a change folded before stays folded, and an erasure the old key signed off before the space learnt the statement stands, since a shred is final when accepted.

**What the lost device keeps:** its copy of every space it was in, as RFC 0003 says plainly, and the account key, valid to every member that has not learnt the next statement.

## Backing up a space's keys

A person who loses their only device loses every space whose only member it was: the relay holds ciphertext, and nobody holds a key. A **space-key backup** keeps those spaces readable with the recovery code alone. The relay keeps a backup of the space's keys, sealed under a **backup key** derived from the recovery code, so a new device that recovers the account opens the backup and reads the space again. The relay never holds the code, so it stays blind. The cost is plain: a leaked code then reads every backed-up space at once, including all past content the backed-up keys open, where without a backup it could only sign ([What a leaked code reads](#what-a-leaked-code-reads)). So the backup is **opt-in per space and off by default**, and the space's status says when a space is backed up (2026-11-23, NOC-498). A backup of every space by default was not taken, nor keeping recovery to the account alone.

### Opting a space in

The app opts a space in or out, with `db.account.backUp(spaceId)` and `db.account.stopBackup(spaceId)`; in Rust `db.account().back_up(&space, recover)` and `stop_backup(&space)`. The person decides through the app's own screens: the SDK has no screen of its own, as for the recovery code. Any space this device is a member of can be backed up. A space whose status says `onlyMember` gains most from it, and the guides point apps to it there, but a shared space gains too: its backup lets a recovered device read at once, before any other admin acts. Narrowing the backup to `onlyMember` spaces was not taken: a space that gains a second member would lose its backup, and with it the reason a person opted in.

The space's status says `backedUp` (Rust `backed_up`) while the relay holds a backup of the space for this account ([RFC 0009, "Sync and status"](0009-sdk-api.md#sync-and-status)). It is false while a backup waits to be written, for example offline, so it never says more than the relay holds.

Which spaces the account backs up, and the backup key's public half, reach the account's other devices through the [account space](#the-account-space). Two collections join the account space's model: `backups`, one object per backed-up space, with its `space`; and `backupKey`, one object, with the `publicKey`, the backup key's 1,216-byte public key. Opting out deletes the space's object and the relay's backup.

A device that has no backup public key yet, as on every account made before backups were built, asks once for the recovery code: `backUp(spaceId, { recover: words })` derives the backup key, writes its public half into the account space and forgets the rest with the code, and `backUp` fails with `invalidValue` when the account space holds no backup public key and no code is given.

### The backup key

```text
backup secret = Argon2id(password = the recovery code's 128 bits (16 bytes),
                         salt     = first 16 bytes of SHA-256("nocentraldb/space-backup-salt" || identity (32 bytes)),
                         t = 3, m = 64 MiB, p = 4, output 32 bytes)                   (RFC 9106)
backup seed   = HKDF-SHA256(ikm = backup secret, salt = none,
                            info = "nocentraldb/space-backup-key")                      32 bytes
backup key    = the X-Wing key pair whose private key is the backup seed;
                its public key is 1,216 bytes
```

**Argon2id,** the memory-hard derivation of RFC 9106, with the second of the two settings it gives, the one for memory-constrained devices. The recovery key itself derives with HKDF alone ([The recovery code](#the-recovery-code)), because the relay holds no ciphertext under it. The backups are such ciphertext, held at the relay, in its backups and in any copy of its store. Against them, **the code's 128 random bits are the bound**: a guesser who holds the relay's store has no shorter way than to try codes. Argon2id matters where part of the code is known, as when someone saw eight of the twelve words: each guess at the rest then costs 64 MiB of memory and a full Argon2id run. RFC 9106's first setting, 2 GiB, was not taken: more than a phone or a browser tab can spend. Nor was HKDF alone, which gives a partly known code no protection.

**The salt** derives from the identity, so every device and every recovery computes it without storing anything. A random salt kept at the relay was not taken: one more item the relay must hand out before recovery can begin, and two devices that opt in at once could draw two.

**The hybrid construction.** Backups sit at the relay and in its backups for years, and they have no format yet, so they take hybrid wrapping from the start (2026-12-05, NOC-771); the key envelopes of [RFC 0003](0003-keys-and-cryptography.md#not-post-quantum-in-v1) stay on their v1 suite. Each space key is sealed with HPKE (RFC 9180) in base mode, with the suite **X-Wing / HKDF-SHA256 / ChaCha20-Poly1305**: X-Wing, X25519 combined with ML-KEM-768 as the IETF's CFRG specifies it, as the KEM, and the key envelope's KDF and AEAD. An X-Wing private key is a 32-byte seed, so the backup seed is the private key and the public key follows from it: only the code holds the secret half, and nothing else is stored (2026-12-09, NOC-816). The crate is the `hpke` crate RFC 0003 already uses, with its `mlkem` feature, which brings RustCrypto's `x-wing` and `ml-kem`, pure Rust. Two limits come with it. X-Wing's IETF specification is not final yet, so a later version of it could change the bytes, and backups would then need a new format and a re-seal. Neither `x-wing` and `ml-kem` nor `argon2` has an audit that we know of. ML-KEM-768 alone was not taken: it is not hybrid, and if it turned out weak nothing would be left. Nor was `hpke-rs` with `libcrux`, a second HPKE implementation beside the one in use, whose path to WebAssembly is less proven, nor a combiner of X25519 and ML-KEM of our own, which is what X-Wing already specifies.

### What a backup holds

A backup holds the space key of the space's **current generation**: one key, or one per head after concurrent rotations ([RFC 0003, "The space key"](0003-keys-and-cryptography.md#the-space-key)). It needs no older generation, because each generation's key chain entry holds the keys before it, so the current key opens the whole history, as for a new member ([RFC 0003, "Sharing a space key with a new member"](0003-keys-and-cryptography.md#sharing-a-space-key-with-a-new-member)).

```text
space-key backup (CBOR map, canonical)
├── 1 space id      16 bytes
├── 2 identity      32 bytes, the recovery key of the account it is for
├── 3 keys          array, one per head: {1 generation id (8 bytes), 2 sealed key (1,168 bytes)}
├── 4 writer        32 bytes, the member id of the device that wrote it
└── 5 signature     64 bytes: the writer's member signing key signs
                    H("nocentraldb/space-backup" || canonical map of keys 1 to 4)

sealed key: the 32-byte space key of that generation, sealed with HPKE in base mode
            to the backup key, with
            info = "nocentraldb/space-backup" || space id (16 bytes) ||
                   generation id (8 bytes, big-endian) || identity (32 bytes)
            bytes: the X-Wing encapsulated key (1,120 bytes) first, then the
                   ciphertext of the space key and its tag (48 bytes), in the
                   order RFC 0019 uses for its sealed request
```

**A rotation updates it.** When a device of the account that is a member of a backed-up space learns a newer generation, it writes the backup again for the new heads. Removing the account's last member from the space removes the backup at the relay. Backing up every generation was not taken: the backup would grow with each rotation, for keys the key chain already holds. Nor was backing up only the generation of the opt-in, which would stop opening the space at its first removal.

### At the relay

The relay keeps one backup per space and identity ([RFC 0007, "Space-key backups"](0007-relay.md#space-key-backups)):

- **Who writes it:** a current member of the space whose certificate names the identity. The relay takes a new backup only if its generations are the stored backup's or descend from them, the same rule as for person-key records.
- **Who deletes it:** the same members, when the app opts out; and the relay itself, once no member whose certificate names the identity is current in the space.
- **Who reads it:** only a connection that shows a device certificate whose account key statement verifies under the identity, with a number no lower than the highest the relay has seen, as for the pairing mailbox ([RFC 0019, "Who reads and who posts"](0019-pairing-through-the-relay.md#who-reads-and-who-posts)). A stranger who knows the identity cannot collect the backups.

The relay keeps backups only for spaces it holds.

### Restoring the spaces

On recovery, after the account comes back ([The recovery code](#the-recovery-code)):

1. The SDK derives the backup key from the code and asks the relay for the identity's backups, showing the new device's certificate.
2. For each backup, it reads the space's control changes through `keys`, opens each sealed key, and accepts it only where the generation's own control change opens under it, as for a key envelope ([RFC 0003, "Primitives"](0003-keys-and-cryptography.md#primitives)).
3. It pulls the space's log and folds it. The space shows in `db.spaces` with no role, and its status says `restored`.

**The recovered device reads only.** It is not a member of the space, and the relay serves it `pull`, `keys`, `person-keys` and `subscribe` for the space, never `push`. Other members do not learn of it. A write to a restored space fails with `notAllowed`. The device writes again when an admin of the space adds it, as after any recovery: the SDK lists the restored spaces whose admins the app asks, as pairing does ([Adding a device or an agent to an account](#adding-a-device-or-an-agent-to-an-account)). Where no other admin exists, the space stays read-only, and the app copies its data into a new space.

Letting a device of the account with a newer statement add itself back with the role the account held was not taken: a certificate would then give a right, which [What a member certificate means for RFC 0008](#what-a-member-certificate-means-for-rfc-0008) rules out, a leaked code could then also write as an admin, and RFC 0008's membership rules would change.

### What a leaked code reads

**Every backed-up space, at once, including all past content the backed-up keys open.** Without a backup, a leaked code lets a thief take over the account's identity and pair devices, but another member must still add them before they read a space; with one, the code alone reads. Nothing at the relay can tell the thief from the person: both hold the code. That is why the backup is opt-in, per space, and why the status says which spaces are backed up. A person who fears the code leaked opts the spaces out, which deletes the backups at the relay but not a copy someone already took.

## What the relay learns

The relay already sees each member's certificate, so which members share an account across spaces, and the sub-agent tree ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). This RFC adds:

- **The account space**: one more space per account, whose members are exactly the account's devices, and when a device joins it or leaves it, so roughly when the person pairs a device or loses one.
- **Account key statements**, once certificates carry them: how often an account changed its account key, which most often means a lost device.
- **Links**, indirectly: the link statements are sealed in the account space, but a member that still carries an old account's certificate joining another account's space links the two accounts for the relay.
- **Space-key backups**: which spaces each account backs up, when a backup is written again, which follows the space's rotations, and when an identity reads its backups, which most often means a recovery, from the network address of the connection that reads.

It learns no key. The account key travels sealed between two devices, mostly not through the relay at all, the recovery code never leaves the person, and a backup is sealed to a key only the code gives. Pairing with two codes involves no relay, so the relay learns nothing of a pairing until the account space changes.

## What this does not do

- **Recovery does not bring back a space whose every member was lost and that has no backup.** The relay holds only ciphertext and nobody holds its key.
- **A backed-up space comes back to read, not to write.** The recovered device writes there again only once an admin adds it; a space whose only admin was lost stays read-only.
- **A leaked recovery code reads every backed-up space,** including all past content the backed-up keys open, and nothing at the relay tells the thief from the person. Opting out deletes the relay's backup, not a copy someone already took ([What a leaked code reads](#what-a-leaked-code-reads)).
- **A backup is only as current as the devices that write it.** A device of the account writes it again when it learns a newer generation; until one does, the backup does not open what is written under that generation.
- **A lost device keeps its copy**, of the spaces and of the account key. Removal stops it from reading what is written next; nothing takes back what it holds.
- **The new account key does not reach a member that has not learnt it**, and the fold refuses the old key only in a space that holds the account key statement entry.
- **Linking does not rewrite memberships.** Other members, the fold and the relay may see two accounts where the person sees one.
- **An account is not a person.** Anybody can draw any number of accounts. The rule that a second account signs off an erasure rests on the admin role, not on accounts being people.
- **Losing every device and the recovery code loses the account.** Nobody can restore it, by design: no server holds anything that could.
- **No directory.** Nothing finds an account by name, address or phone number; people compare fingerprints once, the way messaging apps compare safety numbers.
- **Not post-quantum**, as RFC 0003 says for v1 ([Not post-quantum in v1](0003-keys-and-cryptography.md#not-post-quantum-in-v1)), except the space-key backup, whose seal is hybrid. A backed-up space's key envelopes and changes stay as RFC 0003 seals them.
- **The backup's seal rests on an unfinished specification and on unaudited crates.** X-Wing's IETF specification is not final yet, and `x-wing`, `ml-kem` and `argon2` have no audit that we know of ([The hybrid construction](#the-backup-key)).

## Agreement with GENESIS.md and the decided RFCs

| GENESIS.md says | This RFC |
| --- | --- |
| "The relay never reads content." | No key reaches the relay; the account space is sealed content; pairing passes beside it; a space-key backup is sealed to a key only the recovery code gives. |
| "Never invent cryptography." | Ed25519, HKDF-SHA256 and HPKE as RFC 0003 uses them; BIP-39 only as a word list. No short-code protocol. |
| "Nothing is lost silently." | A space the app opted into a backup survives the loss of every device; `onlyMember` and `backedUp` say which spaces would not. |
| "Never give an agent more than its spaces." | An agent never holds the account key and joins only the spaces chosen for it when it is paired, each added by the device that pairs it. |
| "A developer doesn't need to care about keys." | The app handles invitations, answers and a recovery code it shows once; never key bytes. |
| "Never claim more than the design delivers." | [What this does not do](#what-this-does-not-do) lists what recovery, removal and linking do not reach. |
| "Never change how permissions or spaces behave without telling them plainly." | Every automatic add returns a notice; the status says when losing a device loses a space, and when a backup keeps it readable. |

**Conflicts.** None with GENESIS.md.

### Changes to the decided RFCs

Some choices change other texts. Each change is written into that text in its own pull request, as [How a decided RFC changes](README.md#how-a-decided-rfc-changes) says:

- **RFC 0003**, from the account's identity, the recovery code and the fingerprint: the member certificate carries the account key statement; the key table names the recovery key, held by no device; the sentence that the person keeps "a recovery copy" of the account key becomes the recovery code that derives the recovery key; and the recovery key's derivation, the account key statement, the `info` label `"nocentraldb/account-key"` of a pairing answer and the fingerprint's context string join "Formats of what keys sign and derive".
- **RFC 0008**, from the account's identity: a member checks the chain from the recovery key through the statement to the certificate; accounts are compared by the recovery key, also for the sign-off of an erasure; and a control entry that carries a newer statement into a space, so that the fold refuses certificates and sign-offs by an older account key.
- **RFC 0009**, from the names of pairing, linking and recovery and the recovery code object: `nc.open({ pairing: "request" })`, `db.account.pair({ kind, invitation })`, `db.account.completePairing(answer)`, `nc.open({ recover })` and the recovery code object with `confirm()` join "Accounts and devices" and "Public names".
- **The FAQ**: its answer that the recovery code "restores your account key" becomes that it makes a new account key under the same account.
- **RFC 0003**, from the space-key backup: the backup secret, seed and key, the space-key backup's signed map and the `info` label `"nocentraldb/space-backup"` join "Formats of what keys sign and derive", Argon2id and HPKE with X-Wing join "Primitives", and "Not post-quantum in v1" names the backup as the one hybrid seal.
- **RFC 0009**, from the space-key backup: `db.account.backUp`, `db.account.stopBackup`, the status values `backedUp` and `restored`, and their Rust names join "Accounts and devices", "Sync and status" and "Public names"; `onlyMember`'s description names the backup.

## How this RFC relates to the others

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page); on [RFC 0003](0003-keys-and-cryptography.md), which defines the account key, the [member certificate](0003-keys-and-cryptography.md#member-certificate) and the [account sign-off of a shred](0003-keys-and-cryptography.md#account-sign-off-of-a-shred); on [RFC 0008](0008-membership.md), which places certificates in the genesis and in membership entries; on [RFC 0007](0007-relay.md), whose relay sees certificates and keeps the [space-key backups](0007-relay.md#space-key-backups); on [RFC 0006](0006-local-view.md), which keeps one database per member; and on [RFC 0009](0009-sdk-api.md), which names the entry points this RFC designs ([Accounts and devices](0009-sdk-api.md#accounts-and-devices)).

## Decisions

- **2026-11-11 · An add or a sign-off under an older account key is refused after an account key statement entry.** (NOC-187)
- **2026-11-12 · The pairing answer travels as text, `ncdb-pair-1:`.** (NOC-273)
- **2026-11-12 · The number of a recovered account key.** (NOC-285)
- **2026-11-12 · A device creates the account space with the first app space it creates, and an account-space record's id derives from what it records.** ([decision](../../factory/decisions/2026-11-12-NOC-266-a-device-creates-the-account-space-with-its-first-app-space.md); [decision](../../factory/decisions/2026-11-12-NOC-266-account-space-records-have-ids-derived-from-what-they-record.md))
- **2026-11-13 · A member waiting to be paired shows a fingerprint of its own.** (NOC-288)
- **2026-11-13 · The joining device keeps a pending link statement until the relay confirms it.** ([decision](../../factory/decisions/2026-11-13-NOC-267-a-link-statement-is-kept-before-the-key-record-is-saved.md))
- **2026-11-13 · Other accounts' members do not learn a link in v1.** ([decision](../../factory/decisions/2026-11-13-NOC-269-members-list-shows-a-linked-account.md))
- **2026-11-13 · The account space is the one whose genesis creator is the current account.** ([decision](../../factory/decisions/2026-11-13-NOC-310-the-account-space-is-the-current-accounts.md))
- **2026-11-13 · A linked database creates no account space while it keeps its link statement.** ([decision](../../factory/decisions/2026-11-13-NOC-311-a-linked-database-creates-no-account-space-while-it-keeps-its-link.md))
- **2026-11-14 · A paired device keeps that it joined an account in the table `joined`, beside its log.** ([decision](../../factory/decisions/2026-11-14-NOC-311-a-paired-device-keeps-that-it-joined-beside-its-log.md))
- **2026-11-23 · Confirming the recovery code asks for two of its words back, at positions the SDK picks at random.** ([decision](../../factory/decisions/2026-11-23-NOC-502-confirming-the-recovery-code-asks-for-two-of-its-words-back.md))
- **2026-11-23 · Recovery restores the account and the spaces the app opted into a space-key backup at the relay, sealed under a key derived from the recovery code; off by default.** ([decision](../../factory/decisions/2026-12-06-NOC-498-the-recovery-code-restores-the-account-and-the-spaces-the-app-opted-into-a-space-key-backup.md))
- **2026-11-22 · The view names the account space's collections `$members`, `$memberships`, `$links`, `$statements` and `$wrappedKeys`.** ([decision](../../factory/decisions/2026-11-12-NOC-266-the-view-holds-the-shipped-account-model-under-dollar-names.md))
- **2026-11-29 · `db.account.origin` says whether the database created its account, paired into it or recovered it, kept in the table `origin` beside its log.** ([decision](../../factory/decisions/2026-11-29-NOC-586-db-account-origin-says-whether-the-database-created-paired-or-recovered-its-account.md))
- **2026-11-29 · A database from before the table `origin` works its origin out once, at its next open.** ([decision](../../factory/decisions/2026-11-29-NOC-682-a-database-from-before-the-origin-note-works-it-out-once-at-its-next-open.md))
- **2026-11-29 · A linked database reads `paired`.** ([decision](../../factory/decisions/2026-11-29-NOC-682-a-linked-database-reads-paired.md))
- **2026-11-29 · A database waiting to be paired reads `origin` as `null`.** ([decision](../../factory/decisions/2026-11-29-NOC-682-a-database-waiting-to-be-paired-reads-origin-as-null.md))
- **2026-11-30 · A recovery code recovers onto a database that waits to be paired, and a database that holds an account refuses it.** ([decision](../../factory/decisions/2026-11-30-NOC-710-a-recovery-code-recovers-onto-a-database-waiting-to-be-paired.md))
- **2026-12-05 · The space-key backup seals its keys with a hybrid construction from the start.** ([decision](../../factory/decisions/2026-12-05-NOC-771-the-space-key-backup-seals-its-keys-with-a-hybrid-construction-from-the-start.md))
- **2026-12-09 · The backup key derives from the recovery code with Argon2id (t=3, p=4, 64 MiB) and a salt from the identity, then HKDF to its seed.** ([decision](../../factory/decisions/2026-12-09-NOC-816-the-backup-key-derives-from-the-recovery-code-with-argon2id-t-3-p-4-64-mib-and-a-salt-from-the-identity.md))
- **2026-12-09 · The backed-up space keys are sealed with HPKE in base mode, suite X-Wing / HKDF-SHA256 / ChaCha20-Poly1305, and the backup seed is the X-Wing private key.** ([decision](../../factory/decisions/2026-12-09-NOC-816-the-backed-up-space-keys-are-sealed-with-hpke-base-mode-and-x-wing-hkdf-sha256-chacha20-poly1305.md))
- **2026-12-09 · A space-key backup holds the key of each head of the current generation, and the relay replaces a backup only with one that descends from it.** ([decision](../../factory/decisions/2026-12-09-NOC-816-a-space-key-backup-holds-the-key-of-each-head-of-the-current-generation-and-replaces-only-a-backup-it-descends-from.md))
- **2026-12-09 · The relay keeps one signed backup per space and identity, which current members of that identity write and delete and a device certificate of the identity reads.** ([decision](../../factory/decisions/2026-12-09-NOC-816-the-relay-keeps-one-signed-backup-per-space-and-identity-that-members-of-the-identity-write-and-its-devices-read.md))
- **2026-12-09 · An app opts any space into the backup with `db.account.backUp` and out with `stopBackup`, and the space's status says `backedUp`.** ([decision](../../factory/decisions/2026-12-09-NOC-816-an-app-opts-a-space-into-the-backup-with-db-account-backup-and-the-space-status-says-backedup.md))
- **2026-12-09 · A recovered device reads a backed-up space only, shows it as `restored` with no role, and writes there once an admin adds it.** ([decision](../../factory/decisions/2026-12-09-NOC-816-a-recovered-device-reads-a-backed-up-space-only-shows-it-as-restored-and-writes-once-an-admin-adds-it.md))
- **2026-12-09 · A space-key backup is a canonical CBOR map signed under "nocentraldb/space-backup", and each sealed key's `info` binds its space, generation and identity.** ([decision](../../factory/decisions/2026-12-09-NOC-816-a-space-key-backup-is-a-signed-canonical-cbor-map-and-each-sealed-key-binds-its-space-generation-and-identity.md))
- **2026-12-09 · An account is not a person, and no directory finds an account by name, address or phone number.** ([decision](../../factory/decisions/2026-12-09-NOC-816-rfc-0010-states-that-an-account-is-not-a-person.md); [decision](../../factory/decisions/2026-12-09-NOC-816-rfc-0010-states-that-no-directory-finds-an-account-by-name-address-or-phone-number.md))
- **2026-12-11 · A sealed key in the space-key backup is the X-Wing encapsulated key followed by the ciphertext and tag, in RFC 0019's order.** ([decision](../../factory/decisions/2026-12-11-NOC-904-a-sealed-key-in-the-space-key-backup-is-the-x-wing-encapsulated-key-followed-by-the-ciphertext-and-tag.md))

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0010` lists each decision whose topics name `rfc-0010`, with its date and its file.

## How this RFC is tested

`scripts/rfc-0010.test.mjs` checks the shape of this RFC: that the RFC index lists it, that its status says the owner decided it and when, that it links GENESIS.md and the RFCs it builds on and every link resolves, that it has a section for every part NOC-107 names, that it reads as one design with no list of decisions, rejected options or open questions and no reference to a question's number, that every option not taken still stands in the text, and that the decision log records it. Whether the design is right is the owner's review.
