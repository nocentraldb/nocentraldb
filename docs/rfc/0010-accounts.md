# RFC 0010: Accounts

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-107

This RFC defines accounts: the account key and where it lives, the recovery key that is the account's identity, the recovery code, how a device or an agent joins an account, how the accounts that each database draws today are linked into one, what happens when a device is lost, and what a member certificate signed by an account means for membership. It turns the sketch in [RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key) into a design, so that a person's devices can be linked before the first release, as the owner asked when deciding that each database draws its own account key for now (NOC-95, 2026-11-10).

It builds on [RFC 0003](0003-keys-and-cryptography.md), which defines the account key, and on [RFC 0008](0008-membership.md), which places certificates in membership entries; [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0010: Accounts](https://github.com/nocentraldb/nocentraldb/discussions/154), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built: the account key and its statement, the recovery code, pairing a device or an agent, recovering an account, removing a lost device, the account space, and linking a database's own account. Not built: linking an agent's own account. The space status that says losing this device loses the space, `onlyMember`, came after 0.1.

**Out of scope.** How a work order is claimed and signed off, beyond naming the account key as the key that signs (a later RFC on work orders). Passkeys and how the browser unlocks its keys (RFC 0003 leaves them out). Accounts shared by several people, such as an organisation with many administrators, beyond what one account with several devices gives. Deleting a space. A directory that finds an account by name or address: there is none, and people compare fingerprints.

## Summary

| Question                                   | Answer                                                                                                                                                                         |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| What is an account?                        | A key pair that answers for members: it signs the certificates of its devices and agents, and the sign-off of an erasure. It is not a login, and no server holds it.           |
| Where does the account key live?           | On every device of the account, in the platform keystore next to the member key, as RFC 0003 decided. Never on an agent, never at the relay.                                   |
| What is the account's identity?            | A recovery key that only the recovery code holds. It signs a statement naming the current account key, so a lost device is answered with a new account key.                    |
| What is the recovery code?                 | Twelve words that hold 128 random bits; the recovery key derives from them.                                                                                                    |
| What does it restore?                      | The account, not the spaces: a new device under the account, which other members then add to their spaces.                                                                     |
| How does a device join?                    | Two codes: the new device shows its invitation, a device of the account reads it, the person confirms, and the answer carries the certificate and the sealed account key back. |
| How are per-database accounts linked?      | A database with its own account pairs like a new device; both account keys sign a link; the old key is deleted; memberships already written keep their certificate.            |
| What does a certificate mean for RFC 0008? | Who answers for a member. It is checked once, when the member enters a space, and gives no right of its own.                                                                   |

## Terms

| Term                          | Meaning in this RFC                                                                                                                                                   |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Member, member key, member id | As in RFC 0003 and RFC 0008: a device, an agent or a sub-agent, its two key pairs, and the id that covers both public keys.                                           |
| Account                       | Whatever answers for a set of members: a recovery key, and the account key it names.                                                                                  |
| Account key                   | The Ed25519 signing key that signs member certificates and erasure sign-offs (RFC 0003).                                                                              |
| Recovery key                  | The account's identity: an Ed25519 key derived from the recovery code, held by no device, that names the current account key.                                         |
| Account key statement         | The recovery key's signature on "the account key is K, number n".                                                                                                     |
| Recovery code                 | What the person keeps on paper or in a password manager to recover the account when every device is lost.                                                             |
| Device                        | A member of kind 1 in its certificate: an app's database on a phone, a laptop or in a browser, run by a person.                                                       |
| Agent                         | A member of kind 2: software that runs for an account. It never holds the account key.                                                                                |
| Pairing                       | Adding a device or an agent to an account: it receives a certificate, and a device also receives the account key.                                                     |
| Account space                 | An ordinary space whose members are the account's devices, holding the account's own objects.                                                                         |
| Per-database account          | The account key each database drew for itself on first open before this RFC was built ([RFC 0003, "The account key"](0003-keys-and-cryptography.md#the-account-key)). |
| Linking                       | Turning a per-database account into a part of another account.                                                                                                        |
| Fingerprint                   | A short, readable digest of the account's identity, which people compare once.                                                                                        |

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

**The number of a recovered account key** is the larger of two values: one more than the highest number the device has learned, and the current time in Unix seconds (2026-11-12, NOC-285). A device that recovers from the code alone is a member of nothing, so it cannot learn the account's current number, and a number that is too low would lose to the statement before it and leave a lost device's account key valid. The time is above every number an honest flow signed before, needs no network, and later renewals count on from it; only the recovery key signs a statement, so a thief cannot raise the number. The cost is that numbers jump, from 1 or 2 to about 1.8 billion, which the statement's 8-byte number holds. Reading the account's statements before recovering was not taken: the recovering device is not yet a member of the account space, and possibly of no space at all.

**Databases that exist today.** A database whose key record is still format 1 ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)) holds an account key and no recovery key. On its next ordinary open, the SDK creates a recovery code and statement number 1 for the account key it holds, hands the code to the app as on a new account, and keeps the record as format 2 (2026-11-12, NOC-285). From then on, its certificates carry the statement in the spaces it joins; entries already written stay as written.

**What it restores** is the account, not the spaces. The new device is a member of nothing yet. A space comes back when another member of it, a device of another person's account or an agent, adds the new device. A space whose every member is lost stays unreadable, because the relay holds only ciphertext and nobody holds a key to it. The SDK says so where it matters: when this device is a space's only member, the space's status says that losing this device loses the space (`onlyMember`, [RFC 0009, "Sync and status"](0009-sdk-api.md#sync-and-status)). An app that must not lose a space adds a second member to it, another person or an agent. Recovery reaches no further on purpose: a recovery member derived from the code, added as a reader to every space the account administers, would put a member nobody runs into every member list, and a backup of the space keys at the relay, sealed under a key derived from the code, would need a new store at the relay. With either, a leaked code would read everything instead of only signing. Splitting the code among other people, social recovery, is more for people to manage and to explain; it can come later on top of a recovery key.

**Losing the code.** While a device of the account remains, the person can still use the account, but nobody can make a new account key, so the account can no longer be answered after a lost device; the person makes a new account and links the old one into it. A new recovery code for the same account is not possible without the old one, because the old one is the identity.

## Adding a device or an agent to an account

Pairing uses two codes and no server. It reuses RFC 0009's invitation as the first code:

```ts
// 1. On the new device, a database opened for pairing shows its invitation:
const db = await nc.open({ model, lock, pairing: "request" });
const invitation = await db.invitation(); // public: member id, public keys, kind; no certificate yet
// The app shows it as a QR code (a device) or as text (an agent in a terminal).

// 2. On a device of the account, after the person scanned it and confirmed:
const answer = await db.account.pair({ kind: "device", invitation });
// The app shows the answer as a QR code or text.

// 3. Back on the new device:
await db.account.completePairing(answer); // certificate, and for a device the account key
```

RFC 0009 named `db.account.pair` and `nc.open({ pairing })` and left the rest to this RFC, which names the others. Linking uses the same calls, because linking is pairing a database that already has data, so one flow and one set of names covers both, without a separate `db.account.link`. `nc.open({ model, lock, recover: words })` recovers an account on a new device.

What happens underneath:

1. **The new device** draws its member key, as on every first open, and shows its invitation without a certificate: version 2 of [RFC 0003's invitation](0003-keys-and-cryptography.md#invitation), which only pairing accepts (2026-11-12, NOC-285). Nothing in it is secret.
2. **The device of the account** reads it, and the person confirms on that device that this is their new device or their agent. A device is confirmed only by a scanned code, which proves the two devices are side by side, or by a full fingerprint compared on both screens, because the answer carries the account key: a swapped invitation would hand the account to an attacker. A member waiting to be paired has no account yet, so its invitation's fingerprint is the member's own: SHA-256 over the context string `"nocentraldb/member-fingerprint"` and its member id, shown as 60 digits in twelve blocks of five, as the [account fingerprint](#the-fingerprint) is (2026-11-13, NOC-288). A context string of its own keeps it from ever equalling an account's, which the person compares the same way. `Invitation::fingerprint()` returns it for a version 2 invitation, and the account's recovery-key fingerprint for a certified one. An agent may be paired through any channel the person trusts, such as text copied from the agent's terminal, because it receives no account key, only a certificate, which a person can remove again. A short code compared on both screens is not enough for either: an attacker who draws keys until a short digest matches defeats it, and making it safe needs a commitment protocol we would design ourselves, which GENESIS.md forbids.
3. **The answer** carries the certificate the account key signed, and the account key statement. For a device, it also carries the account key, sealed with HPKE to the new device's agreement key, the same construction as RFC 0003's [key envelope](0003-keys-and-cryptography.md#key-envelope) under its own `info` label, `"nocentraldb/account-key"`. A camera that films the answer learns nothing it can open.
4. **The new device** checks the certificate against its own member id, opens the account key, and is a device of the account. Through the [account space](#the-account-space), it learns the account's other devices and spaces.

On pairing, the account key passes neither through the relay nor through the account space: it travels once, sealed, from one device to the other. Pairing works in island mode, because the two codes need no network, and the relay learns nothing of it. The cost is two scans, or two copy-pastes for an agent. One code and a mailbox at the relay for the rest would need a new request in RFC 0007 and tell the relay when pairings happen; a short code typed on the new device, with a password-authenticated key exchange (PAKE) through such a mailbox, would also need a PAKE crate whose audit we would first have to establish.

**Which spaces a new device joins.** The SDK adds a new device to every space where a device of the account is an admin, with the role the account's devices hold there, and returns one notice per space, because it changes who can read ([GENESIS.md, "What it must never do"](../../factory/GENESIS.md#what-it-must-never-do)). A person expects their new phone to show their data, so the app does not have to add it space by space. Where no device of the account is an admin, the SDK lists the spaces, and the app asks those spaces' admins with the new device's invitation, which their SDK accepts without a fingerprint check, because the account is known to it. Other admins' SDKs do not admit a certified device of a known account on their own: that would let a certificate admit a member without any admin deciding, which RFC 0008 never allows. An agent joins no space automatically: it gets the spaces its task needs and no more.

### The pairing answer

The answer travels as text, as the invitation does: the prefix `ncdb-pair-1:` followed by base64url, without padding, of the bytes below, which a QR code or a copy-paste carries (2026-11-12, NOC-273). It is a fixed layout, as [RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation) is, for the same reasons: compact enough for a QR code and one way to write each answer.

| Offset | Length | Field                 | Bytes                                                                                                                                                      |
| ------ | ------ | --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0      | 1      | version               | `1`                                                                                                                                                        |
| 1      | 1      | kind                  | key 3 of the certificate: `1` device or `2` agent                                                                                                          |
| 2      | 32     | account key           | key 1 of the certificate                                                                                                                                   |
| 34     | 64     | certificate signature | key 5 of the certificate                                                                                                                                   |
| 98     | 32     | recovery key          | key 1 of the account key statement                                                                                                                         |
| 130    | 8      | number                | key 3 of the statement, big-endian, at least 1                                                                                                             |
| 138    | 64     | statement signature   | key 4 of the statement                                                                                                                                     |
| 202    | 1      | sealed key            | `0` for an agent; `1` for a device, and the two fields below follow                                                                                        |
| 203    | 32     | HPKE encapsulated key | the sender's ephemeral X25519 public key                                                                                                                   |
| 235    | 48     | sealed account key    | the 32-byte Ed25519 seed of the account key and the 16-byte tag, sealed as [RFC 0003, "Pairing answer"](0003-keys-and-cryptography.md#pairing-answer) says |
| then   | 1      | link                  | `0`, or `1` when the invitation carried another account's certificate, and the field below follows                                                         |
| then   | 64     | link signature        | the account key's half of the [link statement](#the-link-statement)                                                                                        |

A device's answer is 284 bytes and an agent's 204, 64 more each with a link: about 391 and 284 characters as text, 476 and 370 with a link. The new device rebuilds the rest: its member id, which is key 2 of the certificate, from its own keys, and the statement's key 2 from the certificate's key 1. It refuses the text with `invalidValue`, and reads nothing from it, when the prefix is not `ncdb-pair-1:`, the rest is not unpadded base64url, the version is not one it knows, the kind is not `1` or `2`, the sealed key byte does not match the kind, the number is 0, or the length is not the one the bytes give. Completing the pairing then checks the certificate against its own member id and the statement against the recovery key, and refuses one that does not hold with `invalidCertificate`. A CBOR map was not taken, as for the invitation: the certificate's own map would carry its keys a second time, and the text needs a prefix anyway. Nor was an answer without the statement, which the device would have to fetch from somewhere before its certificate means anything.

### The account space

The account's devices need objects they share: which devices and agents the account certified, which spaces each device belongs to, which accounts are linked into it, and the account key statements. They live in an **account space**: an ordinary space under RFC 0008, created by the account's first device, whose members are the account's devices, each an admin. Its model is one the SDK ships. It needs no new format: its genesis, its adds and its key envelopes are RFC 0008's, and its objects are sealed content the relay cannot read. With no shared record, each device would know only what it did itself: `removeMember` could not find the spaces of a lost device it is not in, and a new device could not learn which spaces to ask for. The cost is that the relay sees one more space per account and when devices join it.

**When it is created, and which one it is.** The account's first device creates the account space with the first app space it creates, not when the database opens (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-a-device-creates-the-account-space-with-its-first-app-space.md)). A relay lets only an account it admits create spaces ([RFC 0007](0007-relay.md)), so an account space created at open would be refused for good on a relay that admits the account only later; the first app space shows that the relay admits the account, and a fresh database holds no change before the app writes one. A device that joins an account another device created, by pairing, creates none. A database that keeps a link statement ([The link statement](#the-link-statement)) creates no account space either, also after a reopen: by the time the relay holds the statement, the database holds the person's account space (NOC-311; [decision](../../factory/decisions/2026-11-13-NOC-311-a-linked-database-creates-no-account-space-while-it-keeps-its-link.md)). A device paired without a link of its own keeps that it joined an account in a table `joined` beside its log, no part of the view, so that a rebuild never drops it and a reopen before the account space reaches the device does not create a second one; it writes the row before it saves its key record, deletes it if that save fails, and deletes it once it holds the account space. A recovered device writes no such row, since it may have to create the account space again when no device of the account is left, and an agent writes none, since it keeps no account space (NOC-312 C3; [decision](../../factory/decisions/2026-11-14-NOC-311-a-paired-device-keeps-that-it-joined-beside-its-log.md)). A database linked into the person's account may also hold the account space its own account created before the link. Its account space is the one whose genesis creator's certificate names the database's current account, by fingerprint, so that a new account key keeps the same account space; while the copy holds none, it has none (NOC-310; [decision](../../factory/decisions/2026-11-13-NOC-310-the-account-space-is-the-current-accounts.md)). The creator is the first member by seniority, which a removal keeps. Until the person's account space arrives, the device writes nothing into an account space, and the old one stays as it is, like any space from before the link. Creating the account space when the database opens, which a relay that admits listed accounts refuses for every account it does not list, was not taken. Nor were a new value of the key record's account byte or a key record format 3 to remember a pairing, which change [RFC 0003](0003-keys-and-cryptography.md)'s open format and leave a database an older SDK no longer opens; choosing the account space by its members, which an add could change; and deleting or leaving the old account space, which would drop records other devices may still read.

**Its model** is one the SDK ships, with its own `model.lock.json` and a `model.id` of its own that every account space's genesis names, so the account spaces of different apps and versions are one space for one account (2026-11-12, NOC-273). Its collections, each object sealed as any content is:

| Collection    | Fields                                                                                                                                        | What an object is                                                                                                     |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `members`     | `memberId` (string, 64 hex digits), `kind` (choice: `device`, `agent`), `removed` (boolean)                                                   | A device or an agent the account certified.                                                                           |
| `memberships` | `member` (link to `members`), `space` (string, 32 hex digits), `role` (choice: `reader`, `writer`, `admin`)                                   | That a member of the account belongs to a space, with its role, which each device writes when it joins or leaves one. |
| `links`       | `account` (string, 64 hex digits, the old account key), `statement` (string, base64url of the [link statement](#the-link-statement))          | An account drawn per database that is part of this one.                                                               |
| `statements`  | `number` (int), `statement` (string, base64url of the canonical [account key statement](0003-keys-and-cryptography.md#account-key-statement)) | Each account key statement of the account.                                                                            |
| `wrappedKeys` | `member` (link to `members`), `number` (int), `sealed` (string, base64url of the HPKE encapsulated key and the sealed seed)                   | A new account key, sealed to one device as a pairing answer seals it.                                                 |

Ids and sealed bytes are strings because RFC 0005 has no field type for bytes. Each device keeps its own records current and must find them again in any copy, also one it reopens or pulls fresh, so a record's object id derives from what it records: a member record's id is the first 16 bytes of SHA-256 of `"nocentraldb/account-member"` and the member id, and a membership record's, of `"nocentraldb/account-membership"`, the member id and the space id. A device that leaves a space deletes its record, and restores the same object when it joins again. The model has one index per collection, through which the SDK reads the records: `byMemberId` on `members`, `bySpace` on `memberships`, `byAccount` on `links`, and `byNumber` on `statements` and on `wrappedKeys` (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-account-space-records-have-ids-derived-from-what-they-record.md)). Random ids with a lookup by field were not taken: every write would need the index to answer "is my record there", and two writes racing on a device could leave two records for one membership.

The database folds the account space by this model and the app's spaces by the app's: the view holds the tables of both, under names an app cannot declare, since a collection name that starts with `$` is reserved for the core ([RFC 0005, "Names"](0005-schema-and-model-lock.md#names)). The account space's collections are `$members`, `$memberships`, `$links`, `$statements` and `$wrappedKeys` in the view, the model's own names with `$` in front; its changes name them without the `$`, which the core adds only where a space's genesis names the shipped model (NOC-266; [decision](../../factory/decisions/2026-11-12-NOC-266-the-view-holds-the-shipped-account-model-under-dollar-names.md)). The account space's genesis names the shipped `model.id`, which the database accepts beside the lock's. The app reads the account space only through `db.account()`. Two other ways were not taken: merging the account collections into the app's own model, which would give every app a different account model, so the devices of two apps could not share one account space; and keeping the account's records outside the view, in tables of the SDK's own, which would be a second fold to build and test.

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

**What the higher number does.** An honest member's SDK that holds statement n refuses to write an add for a certificate under an older statement, and refuses an erasure sign-off by an older account key. The SDK checks it before it writes, and once a member carries statement n into a space with RFC 0008's [account key statement entry](0008-membership.md#account-key-statement-entry), the fold refuses it too: an add or a sign-off under the older account key is not valid when written there, and an add that did not see the entry loses to it (2026-11-11, NOC-187). The SDK of a device of the account writes the entry into every space where the account has a member and the space does not yet hold that number; any member may carry it. A member that has not yet learnt statement n still accepts the old key, a change folded before stays folded, and an erasure the old key signed off before the space learnt the statement stands, since a shred is final when accepted.

**What the lost device keeps:** its copy of every space it was in, as RFC 0003 says plainly, and the account key, valid to every member that has not learnt the next statement.

## What the relay learns

The relay already sees each member's certificate, so which members share an account across spaces, and the sub-agent tree ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). This RFC adds:

- **The account space**: one more space per account, whose members are exactly the account's devices, and when a device joins it or leaves it, so roughly when the person pairs a device or loses one.
- **Account key statements**, once certificates carry them: how often an account changed its account key, which most often means a lost device.
- **Links**, indirectly: the link statements are sealed in the account space, but a member that still carries an old account's certificate joining another account's space links the two accounts for the relay.

It learns no key. The account key travels sealed between two devices, mostly not through the relay at all, and the recovery code never leaves the person. Pairing with two codes involves no relay, so the relay learns nothing of a pairing until the account space changes.

## What this does not do

- **Recovery does not bring back a space whose every member was lost.** The relay holds only ciphertext and nobody holds its key.
- **A lost device keeps its copy**, of the spaces and of the account key. Removal stops it from reading what is written next; nothing takes back what it holds.
- **The new account key does not reach a member that has not learnt it**, and the fold refuses the old key only in a space that holds the account key statement entry.
- **Linking does not rewrite memberships.** Other members, the fold and the relay may see two accounts where the person sees one.
- **An account is not a person.** Anybody can draw any number of accounts. The rule that a second account signs off an erasure rests on the admin role, not on accounts being people.
- **Losing every device and the recovery code loses the account.** Nobody can restore it, by design: no server holds anything that could.
- **No directory.** Nothing finds an account by name, address or phone number; people compare fingerprints once, the way messaging apps compare safety numbers.
- **Not post-quantum**, as RFC 0003 says for v1 ([Not post-quantum in v1](0003-keys-and-cryptography.md#not-post-quantum-in-v1)).

## Agreement with GENESIS.md and the decided RFCs

| GENESIS.md says                                                               | This RFC                                                                                                 |
| ----------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| "The relay never reads content."                                              | No key reaches the relay; the account space is sealed content; pairing passes beside it.                 |
| "Never invent cryptography."                                                  | Ed25519, HKDF-SHA256 and HPKE as RFC 0003 uses them; BIP-39 only as a word list. No short-code protocol. |
| "Never give an agent more than its spaces."                                   | An agent never holds the account key and joins no space automatically.                                   |
| "A developer doesn't need to care about keys."                                | The app handles invitations, answers and a recovery code it shows once; never key bytes.                 |
| "Never claim more than the design delivers."                                  | [What this does not do](#what-this-does-not-do) lists what recovery, removal and linking do not reach.   |
| "Never change how permissions or spaces behave without telling them plainly." | Every automatic add returns a notice; the status says when losing a device loses a space.                |

**Conflicts.** None with GENESIS.md.

### Changes to the decided RFCs

Some choices change other texts. Each change is written into that text in its own pull request, as [How a decided RFC changes](README.md#how-a-decided-rfc-changes) says:

- **RFC 0003**, from the account's identity, the recovery code and the fingerprint: the member certificate carries the account key statement; the key table names the recovery key, held by no device; the sentence that the person keeps "a recovery copy" of the account key becomes the recovery code that derives the recovery key; and the recovery key's derivation, the account key statement, the `info` label `"nocentraldb/account-key"` of a pairing answer and the fingerprint's context string join "Formats of what keys sign and derive".
- **RFC 0008**, from the account's identity: a member checks the chain from the recovery key through the statement to the certificate; accounts are compared by the recovery key, also for the sign-off of an erasure; and a control entry that carries a newer statement into a space, so that the fold refuses certificates and sign-offs by an older account key.
- **RFC 0009**, from the names of pairing, linking and recovery and the recovery code object: `nc.open({ pairing: "request" })`, `db.account.pair({ kind, invitation })`, `db.account.completePairing(answer)`, `nc.open({ recover })` and the recovery code object with `confirm()` join "Accounts and devices" and "Public names".
- **The FAQ**: its answer that the recovery code "restores your account key" becomes that it makes a new account key under the same account.

## How this RFC relates to the others

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page); on [RFC 0003](0003-keys-and-cryptography.md), which defines the account key, the [member certificate](0003-keys-and-cryptography.md#member-certificate) and the [account sign-off of a shred](0003-keys-and-cryptography.md#account-sign-off-of-a-shred); on [RFC 0008](0008-membership.md), which places certificates in the genesis and in membership entries; on [RFC 0007](0007-relay.md), whose relay sees certificates; on [RFC 0006](0006-local-view.md), which keeps one database per member; and on [RFC 0009](0009-sdk-api.md), which names the entry points this RFC designs ([Accounts and devices](0009-sdk-api.md#accounts-and-devices)).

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
- **2026-11-22 · The view names the account space's collections `$members`, `$memberships`, `$links`, `$statements` and `$wrappedKeys`.** ([decision](../../factory/decisions/2026-11-12-NOC-266-the-view-holds-the-shipped-account-model-under-dollar-names.md))

## History

- 2026-11-10 · First published (RFC 0001 to RFC 0010 rewritten as fresh texts, NOC-165)
- 2026-11-12 · RFC 0008 gains the account key statement entry and the provisional erasure (NOC-187, NOC-230, #227)
- 2026-11-12 · RFC 0009 and RFC 0010 record the Rust names and formats of accounts (NOC-262, NOC-273, #267)
- 2026-11-12 · RFC 0003 and RFC 0010 record the pairing invitation, the key record format 2 and recovery's number (NOC-285, #289)
- 2026-11-13 · RFC 0009 and RFC 0010 record the member fingerprint, recovered() and the pending link statement (NOC-288, NOC-289, NOC-291, #298)
- 2026-11-13 · Tests that linking deletes the old key, keeps the fold's old account and old memberships, and certifies new spaces with the new key (NOC-269, #316)
- 2026-11-14 · members.list() shows a linked account's old fingerprint as linked to the person's (MemberInfo::linked_to) (NOC-269, #319)
- 2026-11-19 · The RFC follows the glossary's terms, says under its status what 0.1 builds, and states no stale fact about the code (NOC-362, #387)
- 2026-11-19 · Decisions and History record the decisions and changes since the RFC's publication (NOC-362, #388)
- 2026-11-19 · `removeMember` takes the recovery code (NOC-362, #389)
- 2026-11-20 · Its dependencies moved to the end, content unchanged, at the owner's request (NOC-362, #387)
- 2026-11-22 · The account space says when a device creates it, which one is the account's, how its records' ids and indexes work, and what the table `joined` keeps (NOC-379, NOC-266, NOC-310, NOC-311, #449)
- 2026-11-23 · Its status line and its Decisions entries name nobody who decided; the decision log records it (NOC-454, #449)
- 2026-11-23 · Inline attributions keep the date and the ticket and name nobody who decided; the decision log records it (NOC-481, #475)
- 2026-11-23 · The space status's `onlyMember` is built, in both SDKs, and "What it restores" names it (NOC-494)
- 2026-11-23 · Confirming the recovery code asks for two of its words back (NOC-502, #484)

## How this RFC is tested

`scripts/rfc-0010.test.mjs` checks the shape of this RFC: that the RFC index lists it, that its status says the owner decided it and when, that it links GENESIS.md and the RFCs it builds on and every link resolves, that it has a section for every part NOC-107 names, that it reads as one design with no list of decisions, rejected options or open questions and no reference to a question's number, that every option not taken still stands in the text, and that the decision log records it. Whether the design is right is the owner's review.
