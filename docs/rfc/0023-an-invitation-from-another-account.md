# RFC 0023: An invitation from another account reaches the inviting account through the relay

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-924 · Draft

This RFC lets a person invite someone of another account by e-mail, and lets the invited person's device send its invitation to the inviting account through the relay, so that nobody copies text between them. The inviting account opens an **invitation drop** at the relay, a place for one delivery that an id names; the app mails that id to the invited person; their device seals its invitation to the inviting account and delivers it to the drop; a device of the inviting account receives it and, after one check, adds the new member to the spaces the person chose ([The problem](#the-problem)).

It builds on the pairing mailbox of [RFC 0019](0019-pairing-through-the-relay.md), the invitations of [RFC 0009](0009-sdk-api.md#invitations-and-members) and the user journey of [RFC 0015](0015-relay-admission.md#a-users-journey); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0023 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Draft. It adds messages to the relay protocol, an item to the relay's storage, a seal to RFC 0003's formats and calls to both SDKs, which GENESIS.md reserves for the owner. The owner set one condition on 2026-12-13: an invitation never gives the app's backend or a compromised relay access to a space's content. Under it, pm answered the eighteen questions this RFC put, on 2026-12-13 and 2026-12-17, and the owner decided on 2026-12-17 that `accept` checks the directory's fingerprint for now and that the RFC names an opt-in check of fingerprint words from the start ([History](#history)). That reverses a decided line of RFC 0009, that invitations do not travel through a mailbox at the relay. The owner reviews this text before it merges.

**At 0.1.** Not built. No release carries an invitation through the relay: the app carries it to an admin, or its backend's directory holds it ([RFC 0015, "Inviting someone"](0015-relay-admission.md#inviting-someone)). The [follow-up tickets](#follow-up-tickets) build it once the owner decides.

**Out of scope.** The app's invitation dialog, its e-mail and its member list, which are the app's. Where the app keeps the scope and the role a person chose, beyond the drop's id. Inviting a person into a space without an e-mail or another channel the app provides: the drop's id has to reach the invited person. Pairing a device of the same account, which RFC 0019 does. Moving a project into a space of its own before it is shared ([RFC 0016](0016-moving-an-object.md)).

## Summary

| Question | Answer |
| --- | --- |
| What does the person do? | Chooses "Invite", enters an e-mail address, the scope and a role. Later taps "Add" once the invited person's device delivered its invitation. Nobody copies text. |
| Where does the invitation travel? | Through the relay, to an invitation drop the inviting account opened. |
| How does the inviting account name the place? | A device of the account opens a drop under the account's identity with a random 16-byte id, and the app hands the identity and the id to the invited person, for example in the e-mail's link. |
| How is the delivery sealed? | With HPKE to the account's mailbox key of RFC 0019, which the invited device checks against the identity first. The seal binds the drop's id. |
| How long does a drop live? | Until a time the app chooses, at most 14 days. It takes one delivery. |
| Who receives deliveries? | A device of the inviting account that shows its certificate to the relay, as a device that follows the pairing mailbox does. Agents do not. |
| What does the person check? | The delivered invitation's account fingerprint against the one the app's directory reports for the invited person. The SDK adds from a delivery only with that fingerprint, and returns the directory's notice. Where the app switches it on, the person also checks at least 3 of the invited account's fingerprint words. |
| What does the relay see? | That an account opened a drop, when, and until when; which member delivered to it, from which address, and when. Not the invitation, not the scope, not the role. |
| What limits abuse? | Only who holds the drop's id can deliver, a drop takes one delivery, an account holds at most 64 open drops, deliveries have one size, and the fingerprint check refuses an invitation of another account. |

## The problem

The owner's target picture for inviting a person of another account is:

1. You choose "Invite", enter an e-mail address, and pick the scope, a project or single spaces, and a role.
2. The invited person gets an e-mail, signs in and sets up their device.
3. Their device sends its invitation to your account automatically. You copy nothing.
4. Your device shows "Anna accepted your invitation. Add her?" One tap adds her to the chosen spaces.
5. On the first add of a foreign account, the app may pass the fingerprint its own directory reported.

NoCentralDB has every part except step 3. An invitation is the joining member's public identity and flows from the joining member to an admin ([RFC 0015, "A user's journey"](0015-relay-admission.md#a-users-journey)). RFC 0009 lets the app carry it by any channel, and did not take a mailbox at the relay that carries invitations, because it changes RFC 0007 and lets the relay see who is about to join ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)). RFC 0015 lets an app's backend keep a directory of its users' invitations and tell the inviting devices when a pending invitation can be carried out. RFC 0019's pairing mailbox serves only devices of the same account: a request there is a pairing request, sealed to a key the account derives, and lives 10 minutes.

So today step 3 is the app's to build, through its own backend, or the person copies the invitation by hand. In this RFC the relay carries it, since every device of both accounts already reaches the relay, and it says plainly what the relay learns in exchange ([What the relay sees](#what-the-relay-sees)). Carrying it through the app's backend alone, which changes nothing in NoCentralDB, was not taken.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Account, identity, account key statement, fingerprint | As in RFC 0010. The identity is the recovery key, which `db.account.identity` gives in hexadecimal. |
| Invitation, member certificate | As in RFC 0003. |
| Mailbox key, mailbox record | As in RFC 0019. |
| Inviting account | The account of the person who invites. |
| Invitation drop | A place at the relay for one delivered invitation, under the inviting account's identity and a 16-byte id. |
| Drop id | The 16 random bytes that name a drop. |
| Delivery | An invitation sealed to the inviting account's mailbox key and left in a drop. |

## The flow

```ts
// On a device of the inviting account, when the person chooses "Invite":
const drop = await db.invitations.openDrop({ until });        // { identity, id, until }
await app.backend.invite(email, { scope, role, identity: drop.identity, drop: drop.id });

// On the invited person's device, after it signed in and set up its account:
await db.invitations.deliver({ identity, drop });              // both from the e-mail's link

// On a device of the inviting account:
db.invitations.delivered().subscribe((deliveries) => {
  for (const d of deliveries) show(d.drop, d.fingerprint, d.deliveredAt);
});
const fingerprint = await app.backend.fingerprintOf(email);   // what the directory reports
const { added, notices } = await chosen.accept({ spaces, role, fingerprint });
// with the opt-in check of fingerprint words, also: words: [{ position, word }, …]
// or: await chosen.decline();
```

1. **The person invites.** A device of the inviting account opens a drop: it draws a drop id, and the relay records the drop under the account's identity until the time the app gave ([Opening a drop](#opening-a-drop)). The app keeps the drop id with the scope and the role the person chose, and its backend mails the invited person a link that carries the identity and the drop id.
2. **The invited person signs in** and sets up a device. A new account is created as RFC 0015's [Becoming a user](0015-relay-admission.md#becoming-a-user) says; a device of an existing account opens as it always does.
3. **The invited device delivers.** It fetches the inviting account's mailbox record by the identity, checks it against the identity as RFC 0019 does, seals its own invitation to the mailbox key with the drop id bound in, and delivers it to the drop ([The delivery](#the-delivery)). Nobody copies anything.
4. **A device of the inviting account receives it,** when it connects or, live, while its app follows deliveries ([Who receives deliveries](#who-receives-deliveries)). It opens the delivery with the mailbox key, checks that the invitation belongs to the member that delivered it, and the app shows "Anna accepted your invitation. Add her?", matching the drop id to the scope and role it kept.
5. **One tap adds her.** `accept` takes the spaces, the role and the fingerprint the app's directory reports for the invited person, refuses an invitation whose account fingerprint is another, adds the member to each space as `members.add` does, and closes the drop ([What the person checks](#what-the-person-checks)).

Only the first device of the invited person that opens the link delivers. Its later devices join the spaces as any new device of a member does ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)): where a device of their account is an admin, it adds them; elsewhere their SDK lists the spaces at pairing, and the app asks those spaces' admins, whose SDK adds them without a fingerprint, since the account is known by then ([RFC 0015, "How Ben learns of it, and what happens next"](0015-relay-admission.md#how-ben-learns-of-it-and-what-happens-next)).

## Opening a drop

A device of the inviting account opens a drop with its member certificate, the account key statement it carries and the mailbox record, which the relay checks exactly as it checks a device that follows the pairing mailbox ([RFC 0019, "Who reads and who posts"](0019-pairing-through-the-relay.md#who-reads-and-who-posts)): the certificate's member id is the connection's, its kind is a device, the statement verifies under the identity and the certificate under the account key, the statement's number is no lower than the highest the relay has seen for the identity, and the record's statement is the certificate's. The relay stores the record as RFC 0019 does, so that an invited device can fetch it.

The device draws the **drop id**, 16 random bytes, and gives it with a time `until`. The relay records the drop under the identity and the id, and refuses a drop whose id the identity already holds, or an `until` more than 14 days ahead, with `invalid_drop`, and a 65th open drop of the identity with `rate_limited` and the time until the oldest one lapses. The drop id is the only thing that lets a stranger deliver, so it is drawn, not derived, and travels only in the app's link.

The relay keeps drops only for an account it already serves ([RFC 0015, "How the relay takes it"](0015-relay-admission.md#how-the-relay-takes-it)), as it keeps mailboxes.

## The delivery

The invited device needs two values from the app: the inviting account's identity and the drop id. It fetches the mailbox record with RFC 0019's `mailbox` request and checks it as `requestPairing` does: the account key statement verifies under the identity, and the account key it names signed the mailbox key ([RFC 0019, "The mailbox key"](0019-pairing-through-the-relay.md#the-mailbox-key)). A record that does not hold is refused, and nothing is sealed.

It seals its invitation of version 1 ([RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation)) with HPKE in base mode, the suite RFC 0003 uses for every key envelope:

```text
plaintext  = invitation length (2 bytes, big-endian) || invitation bytes || zero bytes up to 269 bytes
info       = "nocentraldb/invitation-delivery" || recovery key (32 bytes) || statement number (8 bytes, big-endian)
             || drop id (16 bytes)
aad        = empty
sealed     = HPKE encapsulated key (32 bytes) || ciphertext and tag (285 bytes)                   317 bytes
```

The padding makes every delivery the same size, whether its invitation carries a statement or not, so the relay does not learn that from the size; it is a pairing request's size too. The `info` binds the delivery to the inviting account, to the mailbox key it was sealed to and to the drop, so a delivery moved to another drop does not open. An invitation of version 2, which a database opened for pairing shows, cannot join a space ([RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation)), and the SDK does not deliver one.

A device of the inviting account opens a delivery, reads the invitation, refuses one that is not version 1, and checks that the member id it derives from the invitation's two public keys is the member id the relay says delivered it. A delivery that does not open with the mailbox key is neither shown nor declined; one that opens but names another member than the one that delivered it is declined and never shown. A reader refuses a length field that points past the padded plaintext, or padding that is not zero, as RFC 0019 does for its seals.

The invitation is public data. The seal hides from the relay which account the delivering member belongs to, whether its certificate carries a statement, and that the invitation is one: the relay sees a sealed delivery of 317 bytes.

## Who receives deliveries

Only a device of the inviting account. It shows its certificate and the mailbox record, as for opening a drop, and the relay sends it each delivered drop that is still open, then each new one while the connection lasts. A device asks for them when the app subscribes to `db.invitations.delivered()`, and once each time it connects while the account has open drops, so that a delivery made while every device was off reaches the person at the next start. An agent does not receive deliveries: it holds no account key, so it could not open them, and adding a member of another account is the person's call.

A drop lives until its `until`, or until a device of the account closes it. A delivery is kept with its drop, so that every device of the account sees it until one adds the member or declines. A drop takes **one delivery**: a second gets `unknown_request`, as a closed or lapsed drop does. When a device closes the drop, the relay deletes it with its delivery, and tells the account's other devices that follow deliveries that it is closed.

## What the person checks

The drop proves nothing about who delivered. Its id travels in an e-mail, so the person who holds the mailbox, anyone the e-mail was forwarded to, the app's backend and the relay all know it. The relay could deliver an invitation of its own, or an invitation of another account the inviting device already knows, and the app would show "Anna accepted".

So `accept` adds only with a fingerprint: the fingerprint of the account the app's directory reports for the invited person, as RFC 0015 lets an app pass it ([RFC 0015, "Inviting someone"](0015-relay-admission.md#inviting-someone)). The SDK compares it with the account fingerprint of the delivered invitation, and refuses with `invalidValue` when they differ, for a new account and a known one alike; `members.add` asks for a fingerprint only for an account new to the database ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)). For an account new to the database, `accept` returns the directory's notice, which says that the app's directory vouched for the account (NOC-472). The app offers the screen where people compare fingerprints later, as RFC 0015 says.

The directory's fingerprint moves trust to the app's backend, not away from it: a backend that reports a fingerprint of its own and delivers its own invitation adds a reader nobody chose, as with the directory today. With this check alone, an invitation keeps the backend away from a space's content only while the backend is honest. An app whose people compare fingerprints passes the one they compared.

**Checking fingerprint words.** An app can switch on a second check that does not rest on the backend. The invited person's device shows its account's fingerprint words, `db.account.fingerprintWords()` ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)), and the person who invites reads at least 3 of them through any channel they trust, such as a call, before the account becomes a member. The app passes them to `accept` as `words`, each a `{ position, word }` as `db.account.fingerprintWordsMatch` takes them, at positions from 1 to 32 that it picks at random at the moment it checks, never fixed or reused ones; in Rust a `&[(usize, &str)]`, as `Account::fingerprint_words_match` takes them. The SDK adds only when every word matches the delivered invitation's account fingerprint words, ignoring letter case and the spacing around a word. A word that does not match closes the delivery: nobody is added, and the person invites again. The words check only part of the account's fingerprint, so they make it unlikely, not impossible, that another account is added; the whole fingerprint compared on both screens is the full check. The check runs on the inviting device and nothing of it travels, so switching it on changes no format.

## In the protocol

RFC 0007 gains these messages, numbered by its rule: key 1 the type, key 2 the request id where there is one, then the fields in the order listed ([RFC 0007, "The keys of each message"](0007-relay.md#the-keys-of-each-message)).

| Message | Direction | Keys after key 1 |
| --- | --- | --- |
| `open-drop` | member → relay | 2 req, 3 certificate, 4 mailbox record, 5 drop id, 6 until |
| `close-drop` | member → relay | 2 req, 3 drop id |
| `deliver-invitation` | member → relay | 2 req, 3 identity, 4 drop id, 5 sealed |
| `follow-deliveries` | member → relay | 2 req, 3 certificate, 4 mailbox record |
| `unfollow-deliveries` | member → relay | 2 req |
| `invitation-delivered` | relay → member | 3 drop id, 4 member id, 5 delivered at, 6 until, 7 sealed |
| `drop-closed` | relay → member | 3 drop id, 4 reason |

```text
inviting device → relay   open-drop             {req, certificate, mailbox record, drop id, until}
relay → inviting device   ok                    {req}
invited device → relay    mailbox               {req, identity}
relay → invited device    mailbox               {req, identity, mailbox record}
invited device → relay    deliver-invitation    {req, identity, drop id, sealed}
relay → invited device    ok                    {req}
inviting device → relay   follow-deliveries     {req, certificate, mailbox record}
relay → inviting device   ok                    {req}
relay → inviting device   invitation-delivered  {drop id, member id, delivered at, until, sealed}
inviting device → relay   close-drop            {req, drop id}
relay → inviting device   ok                    {req}
relay → other devices     drop-closed           {drop id, reason: "closed"}
```

- **`deliver-invitation`** is refused with `unknown_mailbox` when the relay holds no record for the identity, and with `unknown_request` when the identity holds no open drop of that id, or the drop already holds a delivery. The relay does not tell these apart for a stranger, so a delivering member cannot probe which drops exist.
- **`follow-deliveries`** lasts as long as its connection, or until `unfollow-deliveries`, and replays every open drop that holds a delivery, as `follow-mailbox` replays requests. The same delivery may arrive twice, live and replayed; a client keys it by its drop id.
- **`drop-closed`** gives `"closed"` when a device of the account closed it, after an add or a decline, and `"lapsed"` when its `until` passed.
- **Error codes.** `not_allowed`, `malformed`, `rate_limited`, `unknown_mailbox` and `unknown_request` keep their meaning, for a certificate that does not pass, bytes of the wrong shape or length, the 65th open drop, a missing record, and a drop that is not open. A repeated drop id and an `until` past 14 days get a new code, `invalid_drop`, which the SDK reports as `invalidValue`: the client draws a new id or a shorter `until` and tries again, and `malformed` keeps meaning a bug.

## In the backend

The checks run in the relay core; a backend only stores ([RFC 0007, "The backend interface"](0007-relay.md#the-backend-interface)). On AWS, the drops live in RFC 0019's table `pairing`, partitioned by identity, each with its `until` as a time-to-live attribute, and the relay treats a drop past its `until` as gone, as it does for a pairing request. A drop and its delivery cost a few writes and well under a cent. DynamoDB's point-in-time recovery keeps sealed deliveries for 35 days.

## In the SDK

Both SDKs gain a handle `db.invitations`:

- **`openDrop({ until })`**, on a device of the account, opens a drop and returns `{ identity, id, until }`, the identity and the id as hexadecimal text for the app's link. `until` defaults to 7 days, and more than 14 fails with `invalidValue` before anything reaches the relay.
- **`deliver({ identity, drop })`**, on any database with an account, fetches and checks the mailbox record, seals the database's own invitation and delivers it. It fails with `invalidValue` for an identity or drop id of the wrong form, `invalidCertificate` for a record that does not verify, `unknownMailbox` when the relay holds no record, and `invitationExpired` when the drop is not open.
- **`delivered()`**, on a device of the account, returns a report whose `current()` gives the open deliveries and whose `subscribe(listener)` follows them, as `pairingRequests()` does. Each gives its `drop` id, the `invitation`, its account `fingerprint`, `deliveredAt`, `until`, `accept({ spaces, role, fingerprint, words })`, where `words` is optional, and `decline()`. `accept` refuses a fingerprint that is not the invitation's with `invalidValue`. With `words`, the opt-in check of [Checking fingerprint words](#what-the-person-checks), it also refuses fewer than 3 words, a position given twice or a position outside 1 to 32 with `invalidValue`; a word that does not match fails with `invalidValue` naming its position and closes the drop, so nobody is added and each delivery allows one word check. It adds the member to each space as `members.add` does, returns `{ added, notices }` and closes the drop; `decline` closes it without an add.
- **`closeDrop(id)`** withdraws a drop the person no longer wants.
- **No key bytes** reach the app on either side. It handles an identity and a drop id, which it mails, an invitation and a fingerprint, which are public.

## What the relay sees

The relay reads no delivery and holds no key that opens one. Stated plainly (principle 4), it learns:

- **That an account invites:** its identity, its mailbox record, which is public, and which of its devices open drops or receive deliveries, when and from which network address, and until when each drop lives.
- **For each delivery:** the identity and the drop it is for, the member id that delivered it and that member's public keys, its network address, when it was delivered, and whether the drop was closed or lapsed, and when. Every delivery has the same size.
- **Who is about to join:** with a drop, at the delivery, before the member is in any space of the inviting account. This is what RFC 0009 did not take a mailbox for.
- **Invitations that did not happen.** A drop that was declined or lapsed shows an attempt.

It does not learn the scope or the role, which stay with the app. The relay's logs hold identities, drop ids, member ids, sizes and times, never a sealed delivery. Backups hold sealed deliveries for as long as they are kept: 35 days of point-in-time recovery on AWS.

## What this does not do

- **It does not prove who delivered.** Anyone with the drop id can deliver, the relay included. The fingerprint the app's directory reports decides; the drop only carries.
- **It rests on the app's backend for whom it adds.** Until the app switches on the check of fingerprint words, whom `accept` adds rests on the fingerprint the app's backend reports. The words check only part of the account's fingerprint, so with them it is unlikely, not impossible, that another account is added.
- **It does not add anyone by itself.** A person taps "Add" on a device of the inviting account, and no server adds a member.
- **It does not stop the relay from withholding.** The relay can drop a drop, a delivery or a record, or tell a device that a drop lapsed. It cannot read a delivery, nor make the SDK add an account whose fingerprint differs from the one the app passes.
- **It does not work without the relay.** In island mode the invitation is carried by hand.
- **Not post-quantum,** as all of v1's seals ([RFC 0003, "Not post-quantum in v1"](0003-keys-and-cryptography.md#not-post-quantum-in-v1)). A delivery holds only public data, so a future break reveals the invitation, not a key.

## Agreement with GENESIS.md

- **The owner's condition: an invitation never gives the app's backend or a compromised relay access to a space's content** (2026-12-13). The relay and the app's backend pass along only a delivery sealed to the inviting account's mailbox key, and `accept` adds only the account whose fingerprint the app passes, so a relay that delivers another account's invitation adds nobody. Against the app's backend itself, the condition holds only while the backend is honest. The check of fingerprint words, where an app switches it on, checks only part of the account's fingerprint, so it makes it unlikely, not impossible, that another account is added.
- **Principle 1, the relay never reads content.** A delivery is sealed with HPKE to a key the relay does not hold, and holds public data only.
- **Principle 4, say plainly what it does not do.** [What the relay sees](#what-the-relay-sees) lists the new metadata, the early link between the inviting account and the joining member included, and [What this does not do](#what-this-does-not-do) the limits.
- **Principle 5, developers do not handle keys.** The app handles an identity, a drop id, an invitation and a fingerprint, all public.
- **Never add a hidden reader.** The person adds the member, only with the fingerprint the app's directory reports or the people compared, and the fingerprint words the person read where the app checks them, and the new member is visible in the member list.
- **Never invent cryptography.** HPKE base mode with the suite and the mailbox key of RFC 0019; the drop id is random bytes, not a key.
- **Conflicts.** None with GENESIS.md. It reverses RFC 0009's line against a mailbox for invitations, and RFC 0003, 0007, 0009 and 0019 change once this RFC is decided ([History](#history)).

## Follow-up tickets

Once the owner decides, each is its own build ticket, test first:

- **The seal** in the core: the delivery, with vectors under `docs/rfc/vectors/`.
- **The relay:** the messages, the checks and limits, the SQLite and AWS backends, and the backend test suite.
- **The SDKs:** `db.invitations` in both SDKs, with `accept`'s opt-in check of fingerprint words, and an end-to-end test in which a device of one account invites a device of another through a relay.
- **The directory's notice** from `accept`, with NOC-472, which builds it for `members.add`.
- **The guides:** how an app mails the link, keeps the scope and role, and reports the fingerprint.

## How this RFC is tested

The RFC tests in `scripts/` check this file's form: its status and what 0.1 builds, its links and the headings they name, its terms against the glossary, and its record. The design is tested when it is built, by the tickets above.

## How this RFC relates to the others

It carries [RFC 0003](0003-keys-and-cryptography.md)'s invitation through the relay of [RFC 0007](0007-relay.md), sealed to [RFC 0019](0019-pairing-through-the-relay.md)'s mailbox key and checked as RFC 0019 checks a device of the account; it reverses a line of [RFC 0009](0009-sdk-api.md) and adds calls to it; it serves only the accounts a relay admits under [RFC 0015](0015-relay-admission.md), whose directory reports the fingerprint it checks; and it adds members as [RFC 0008](0008-membership.md) does.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0023` lists each decision whose topics name `rfc-0023`, with its date and its file.
