# RFC 0023: An invitation from another account reaches the inviting account through the relay

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-924 · Draft

This RFC lets a person invite someone of another account by e-mail, and lets the invited person's device send its invitation to the inviting account through the relay, so that nobody copies text between them. The inviting account opens an **invitation drop** at the relay, a place for one delivery that an id names; the app mails that id to the invited person; their device seals its invitation to the inviting account and delivers it to the drop; a device of the inviting account receives it and, after one check, adds the new member to the spaces the person chose ([The problem](#the-problem)).

It builds on the pairing mailbox of [RFC 0019](0019-pairing-through-the-relay.md), the invitations of [RFC 0009](0009-sdk-api.md#invitations-and-members) and the user journey of [RFC 0015](0015-relay-admission.md#a-users-journey); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0023 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Draft, for the owner to decide. It adds messages to the relay protocol, an item to the relay's storage, a seal to RFC 0003's formats and calls to both SDKs, which GENESIS.md reserves for the owner, and it would reverse a decided line of RFC 0009, that invitations do not travel through a mailbox at the relay. Every choice names its options and a recommendation; [Questions for the owner](#questions-for-the-owner) lists them, Q1 to Q18. The text below describes the recommended answers, and every name in it is a proposal.

**At 0.1.** Not built. No release carries an invitation through the relay: the app carries it to an admin, or its backend's directory holds it ([RFC 0015, "Inviting someone"](0015-relay-admission.md#inviting-someone)). The [follow-up tickets](#follow-up-tickets) build it once the owner decides.

**Out of scope.** The app's invitation dialog, its e-mail and its member list, which are the app's. Where the app keeps the scope and the role a person chose, beyond the drop's id ([Q10](#questions-for-the-owner)). Inviting a person into a space without an e-mail or another channel the app provides: the drop's id has to reach the invited person. Pairing a device of the same account, which RFC 0019 does. Moving a project into a space of its own before it is shared ([RFC 0016](0016-moving-an-object.md)).

## Summary

| Question | Answer |
| --- | --- |
| What does the person do? | Chooses "Invite", enters an e-mail address, the scope and a role. Later taps "Add" once the invited person's device delivered its invitation. Nobody copies text. |
| Where does the invitation travel? | Through the relay, to an invitation drop the inviting account opened (Q1). |
| How does the inviting account name the place? | A device of the account opens a drop under the account's identity with a random 16-byte id, and the app hands the identity and the id to the invited person, for example in the e-mail's link (Q3). |
| How is the delivery sealed? | With HPKE to the account's mailbox key of RFC 0019, which the invited device checks against the identity first. The seal binds the drop's id (Q4). |
| How long does a drop live? | Until a time the app chooses, at most 14 days. It takes one delivery (Q5). |
| Who receives deliveries? | A device of the inviting account that shows its certificate to the relay, as a device that follows the pairing mailbox does. Agents do not (Q6). |
| What does the person check? | The delivered invitation's account fingerprint against the one the app's directory reports for the invited person. The SDK adds from a delivery only with that fingerprint, and returns the directory's notice (Q7). |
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

So today step 3 is the app's to build, through its own backend, or the person copies the invitation by hand. This RFC proposes that the relay carries it, since every device of both accounts already reaches the relay, and says plainly what the relay learns in exchange ([What the relay sees](#what-the-relay-sees)). Carrying it through the app's backend alone remains the option that changes nothing in NoCentralDB ([Q1](#questions-for-the-owner)).

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Account, identity, account key statement, fingerprint | As in RFC 0010. The identity is the recovery key, which `db.account.identity` gives in hexadecimal. |
| Invitation, member certificate | As in RFC 0003. |
| Mailbox key, mailbox record | As in RFC 0019. |
| Inviting account | The account of the person who invites. |
| Invitation drop | A place at the relay for one delivered invitation, under the inviting account's identity and a 16-byte id (Q11). |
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
// or: await chosen.decline();
```

1. **The person invites.** A device of the inviting account opens a drop: it draws a drop id, and the relay records the drop under the account's identity until the time the app gave ([Opening a drop](#opening-a-drop)). The app keeps the drop id with the scope and the role the person chose, and its backend mails the invited person a link that carries the identity and the drop id.
2. **The invited person signs in** and sets up a device. A new account is created as RFC 0015's [Becoming a user](0015-relay-admission.md#becoming-a-user) says; a device of an existing account opens as it always does.
3. **The invited device delivers.** It fetches the inviting account's mailbox record by the identity, checks it against the identity as RFC 0019 does, seals its own invitation to the mailbox key with the drop id bound in, and delivers it to the drop ([The delivery](#the-delivery)). Nobody copies anything.
4. **A device of the inviting account receives it,** when it connects or, live, while its app follows deliveries ([Who receives deliveries](#who-receives-deliveries)). It opens the delivery with the mailbox key, checks that the invitation belongs to the member that delivered it, and the app shows "Anna accepted your invitation. Add her?", matching the drop id to the scope and role it kept.
5. **One tap adds her.** `accept` takes the spaces, the role and the fingerprint the app's directory reports for the invited person, refuses an invitation whose account fingerprint is another, adds the member to each space as `members.add` does, and closes the drop ([What the person checks](#what-the-person-checks)).

The invited person's later devices join the spaces as any new device of a member does: their SDK lists the spaces whose admins the app asks, and an admin adds them without a fingerprint, since the account is known by then ([RFC 0015, "How Ben learns of it, and what happens next"](0015-relay-admission.md#how-ben-learns-of-it-and-what-happens-next); Q8).

## Opening a drop

A device of the inviting account opens a drop with its member certificate, the account key statement it carries and the mailbox record, which the relay checks exactly as it checks a device that follows the pairing mailbox ([RFC 0019, "Who reads and who posts"](0019-pairing-through-the-relay.md#who-reads-and-who-posts)): the certificate's member id is the connection's, its kind is a device, the statement verifies under the identity and the certificate under the account key, the statement's number is no lower than the highest the relay has seen for the identity, and the record's statement is the certificate's. The relay stores the record as RFC 0019 does, so that an invited device can fetch it.

The device draws the **drop id**, 16 random bytes, and gives it with a time `until`. The relay records the drop under the identity and the id, and refuses a drop whose id the identity already holds, or an `until` more than 14 days ahead, with the code Q18 names, and a 65th open drop of the identity with `rate_limited` and the time until the oldest one lapses. The drop id is the only thing that lets a stranger deliver, so it is drawn, not derived, and travels only in the app's link.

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

The check moves trust to the app's backend, not away from it: a backend that reports a fingerprint of its own and delivers its own invitation adds a reader nobody chose, as with the directory today. An app whose people compare fingerprints passes the one they compared.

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
- **Error codes.** `not_allowed`, `malformed`, `rate_limited`, `unknown_mailbox` and `unknown_request` keep their meaning, for a certificate that does not pass, bytes of the wrong shape or length, the 65th open drop, a missing record, and a drop that is not open. A repeated drop id and an `until` past 14 days get the code Q18 names.

## In the backend

The checks run in the relay core; a backend only stores ([RFC 0007, "The backend interface"](0007-relay.md#the-backend-interface)). On AWS, the drops live in RFC 0019's table `pairing`, partitioned by identity, each with its `until` as a time-to-live attribute, and the relay treats a drop past its `until` as gone, as it does for a pairing request. A drop and its delivery cost a few writes and well under a cent. DynamoDB's point-in-time recovery keeps sealed deliveries for 35 days.

## In the SDK

Both SDKs gain a handle `db.invitations` (Q9):

- **`openDrop({ until })`**, on a device of the account, opens a drop and returns `{ identity, id, until }`, the identity and the id as hexadecimal text for the app's link. `until` defaults to 7 days, and more than 14 fails with `invalidValue` before anything reaches the relay.
- **`deliver({ identity, drop })`**, on any database with an account, fetches and checks the mailbox record, seals the database's own invitation and delivers it. It fails with `invalidValue` for an identity or drop id of the wrong form, `invalidCertificate` for a record that does not verify, `unknownMailbox` when the relay holds no record, and `invitationExpired` when the drop is not open.
- **`delivered()`**, on a device of the account, returns a report whose `current()` gives the open deliveries and whose `subscribe(listener)` follows them, as `pairingRequests()` does. Each gives its `drop` id, the `invitation`, its account `fingerprint`, `deliveredAt`, `until`, `accept({ spaces, role, fingerprint })` and `decline()`. `accept` refuses a fingerprint that is not the invitation's with `invalidValue`, adds the member to each space as `members.add` does, returns `{ added, notices }` and closes the drop; `decline` closes it without an add.
- **`closeDrop(id)`** withdraws a drop the person no longer wants.
- **No key bytes** reach the app on either side. It handles an identity and a drop id, which it mails, an invitation and a fingerprint, which are public.

## What the relay sees

The relay reads no delivery and holds no key that opens one. Stated plainly (principle 4), it learns:

- **That an account invites:** its identity, its mailbox record, which is public, and which of its devices open drops or receive deliveries, when and from which network address, and until when each drop lives.
- **For each delivery:** the identity and the drop it is for, the member id that delivered it and that member's public keys, its network address, when it was delivered, and whether the drop was closed or lapsed, and when. Every delivery has the same size.
- **Who is about to join,** earlier than before: without a drop, the relay learns of a new member when the membership entry reaches the space; with a drop, at the delivery, before the member is in any space of the inviting account. This is what RFC 0009 did not take a mailbox for.
- **Invitations that did not happen.** A drop that was declined or lapsed shows an attempt.

It does not learn the scope or the role, which stay with the app (Q10). The relay's logs hold identities, drop ids, member ids, sizes and times, never a sealed delivery (Q12). Backups hold sealed deliveries for as long as they are kept: 35 days of point-in-time recovery on AWS.

## What this does not do

- **It does not prove who delivered.** Anyone with the drop id can deliver, the relay included. The fingerprint the app's directory reports, or one the people compared, decides; the drop only carries.
- **It does not add anyone by itself.** A person taps "Add" on a device of the inviting account, and no server adds a member.
- **It does not stop the relay from withholding.** The relay can drop a drop, a delivery or a record, or tell a device that a drop lapsed. It cannot read a delivery, nor make the SDK add an account whose fingerprint differs from the one the app passes (Q7).
- **It does not work without the relay.** In island mode the invitation is carried by hand.
- **Not post-quantum,** as all of v1's seals ([RFC 0003, "Not post-quantum in v1"](0003-keys-and-cryptography.md#not-post-quantum-in-v1)). A delivery holds only public data, so a future break reveals the invitation, not a key.

## Questions for the owner

Each question has options and a recommendation. The text above describes the recommended answers. pm puts them to the owner in a ticket of their own.

| | Question | Options | Recommended |
| --- | --- | --- | --- |
| Q1 | Where does the invitation travel? | **A.** Through the relay, to a drop the inviting account opened; RFC 0009's line that a mailbox at the relay carrying invitations was not taken (NOC-64) is reversed. **B.** Through the app's backend only, as RFC 0015 describes; NoCentralDB changes nothing and the guides show how. **C.** Through the inviting account's pairing mailbox of RFC 0019, by identity, with no drop. | A |
| Q2 | Is this a new RFC or a change to RFC 0019? | **A.** A new RFC 0023, which changes RFC 0003, 0007, 0009 and 0019 once decided. **B.** A part R3 of RFC 0019. | A |
| Q3 | How does the inviting account name the place to deliver to? | **A.** A device of the account opens a drop with a random 16-byte id under the identity, and the app mails the identity and the id. **B.** The app's backend mints the id, and the relay takes a delivery for any id of an identity it serves. **C.** No id: anybody who knows the identity delivers. | A |
| Q4 | How is the delivery sealed? | **A.** HPKE to RFC 0019's mailbox key, checked against the identity, `info` `"nocentraldb/invitation-delivery"` with the drop id, padded to 317 bytes. **B.** To a key drawn for each drop, kept in the account space. **C.** Not sealed: the invitation is public. | A |
| Q5 | How long does a drop live, and what does it hold? | **A.** Until the app's `until`, 7 days by default and 14 at most; one delivery; at most 64 open drops per identity. **B.** 30 days at most, several deliveries per drop. **C.** 10 minutes, as a pairing request. | A |
| Q6 | Who receives deliveries? | **A.** A device of the inviting account, checked as for following the pairing mailbox, when the app subscribes and once at each connection while drops are open. **B.** Only while the app subscribes. **C.** Agents of the account too. | A |
| Q7 | What does the person check before the add? | **A.** `accept` requires the fingerprint the directory reports, for a new and a known account alike, and returns the directory's notice for a new one. **B.** As `members.add`: a fingerprint only for an account new to the database. **C.** The people always compare fingerprints. | A |
| Q8 | Which of the invited person's devices deliver? | **A.** The first device that opens the link; later devices join through the admins, as RFC 0015 says. **B.** Every device of the invited account, into one drop that takes several. | A |
| Q9 | The public names in the SDK. | **A.** `db.invitations` with `openDrop`, `deliver`, `delivered`, `accept`, `decline`, `closeDrop`, and the error `invitationExpired`. **B.** Other names the owner gives. | A |
| Q10 | Where do the scope and the role live? | **A.** With the app, under the drop id; the relay holds only the drop. **B.** Sealed in the drop at the relay, so the invited device can show them. | A |
| Q11 | The wire and storage names. | **A.** The term invitation drop; the messages of [In the protocol](#in-the-protocol), with no new error code beyond Q18's; drops in the table `pairing` on AWS. **B.** Other names, or a table of their own. | A |
| Q12 | Do drops and deliveries follow RFC 0019's rules for pairing requests? | **A.** Yes, each rule applied to them: `open-drop` and `follow-deliveries` are checked as `follow-mailbox` is; `open-drop` stores the mailbox record as `follow-mailbox` does; drops are kept only for accounts the relay serves; a reader checks that the invitation's member id is the member that delivered it, and refuses a length field past the padding or non-zero padding (NOC-746); a delivery that does not open is neither shown nor declined, one that names another member is declined and never shown (NOC-732); `follow-deliveries` lasts as long as its connection, and a delivery may arrive twice and is keyed by its drop id (NOC-807); on AWS drops are partitioned by identity with `until` as time to live, and a drop past its `until` counts as gone; the logs hold identities, drop ids, member ids, sizes and times, never a sealed delivery. **B.** Rules of their own, decided one by one. | A |
| Q13 | The delivery's layout. | **A.** As a pairing request's: HPKE base mode with RFC 0003's suite; only an invitation of version 1, which `deliver` checks before it seals and a reader checks after it opens; a 2-byte big-endian length, zero padding up to 269 bytes; `info` with the recovery key (32 bytes), the statement number (8 bytes, big-endian) and the drop id (16 bytes); empty `aad`; 32 bytes of encapsulated key and 285 of ciphertext and tag. **B.** Another layout. | A |
| Q14 | A drop's life. | **A.** `accept` and `decline` close the drop; a delivery stays with its drop until then, so every device of the account sees it; closing deletes the drop with its delivery and sends `drop-closed` with `"closed"` to the account's other followers, and a lapse sends `"lapsed"`. **B.** A delivery is deleted once one device received it. | A |
| Q15 | Which code answers which case? | **A.** `rate_limited`, with the time until the oldest lapses, for a 65th drop, and the code of Q18 for a repeated drop id or an `until` past 14 days; `unknown_mailbox` when the identity has no record; `unknown_request` for a drop that is not open, has a delivery, or does not exist, alike, so a stranger cannot probe which drops exist; in the SDK `invalidValue` for an identity or drop id of the wrong form, an `until` past 14 days, checked before anything reaches the relay, and a fingerprint at `accept` that is not the invitation's; `invalidCertificate` for a mailbox record that does not verify; `unknownMailbox`; `invitationExpired` when the drop is not open. **B.** Other codes, or a new relay code for drops. | A |
| Q16 | The messages' directions, keys and fields. | **A.** As the table in [In the protocol](#in-the-protocol). **B.** Another layout. | A |
| Q17 | What the SDK calls return. | **A.** `openDrop` returns `{ identity, id, until }`, both as hexadecimal text; `deliver` works on any database with an account; `delivered()` is a report with `current()` and `subscribe(listener)`, each delivery with its `drop`, `invitation`, `fingerprint`, `deliveredAt` and `until`; `accept` returns `{ added, notices }`; `decline` closes without an add. **B.** Other shapes. | A |
| Q18 | Which relay code answers a repeated drop id or an `until` past 14 days? | **A.** A new code, `invalid_drop`, which the SDK reports as `invalidValue`: the client draws a new id or a shorter `until` and tries again. **B.** `malformed`, widened to cover them, which changes RFC 0007's definition ("the frame is not well-formed or not canonical CBOR", reported as a bug and never retried) and RFC 0019's use of it. **C.** `rate_limited` for the `until`, as a limit, and `invalid_drop` for the id. | A |

## Agreement with GENESIS.md

- **Principle 1, the relay never reads content.** A delivery is sealed with HPKE to a key the relay does not hold, and holds public data only.
- **Principle 4, say plainly what it does not do.** [What the relay sees](#what-the-relay-sees) lists the new metadata, the early link between the inviting account and the joining member included, and [What this does not do](#what-this-does-not-do) the limits.
- **Principle 5, developers do not handle keys.** The app handles an identity, a drop id, an invitation and a fingerprint, all public.
- **Never add a hidden reader.** The person adds the member, only with the fingerprint the app's directory reports or the people compared, and the new member is visible in the member list.
- **Never invent cryptography.** HPKE base mode with the suite and the mailbox key of RFC 0019; the drop id is random bytes, not a key.
- **Conflicts.** None with GENESIS.md. It conflicts with RFC 0009's decided line against a mailbox for invitations ([Q1](#questions-for-the-owner)).

## Follow-up tickets

Once the owner decides, each is its own build ticket, test first:

- **The seal** in the core: the delivery, with vectors under `docs/rfc/vectors/`.
- **The relay:** the messages, the checks and limits, the SQLite and AWS backends, and the backend test suite.
- **The SDKs:** `db.invitations` in both SDKs, and an end-to-end test in which a device of one account invites a device of another through a relay.
- **The directory's notice** from `accept`, with NOC-472, which builds it for `members.add`.
- **The guides:** how an app mails the link, keeps the scope and role, and reports the fingerprint.

## How this RFC is tested

The RFC tests in `scripts/` check this file's form: its status and what 0.1 builds, its links and the headings they name, its terms against the glossary, and its record. The design is tested when it is built, by the tickets above.

## How this RFC relates to the others

It carries [RFC 0003](0003-keys-and-cryptography.md)'s invitation through the relay of [RFC 0007](0007-relay.md), sealed to [RFC 0019](0019-pairing-through-the-relay.md)'s mailbox key and checked as RFC 0019 checks a device of the account; it reverses a line of [RFC 0009](0009-sdk-api.md) and adds calls to it; it serves only the accounts a relay admits under [RFC 0015](0015-relay-admission.md), whose directory reports the fingerprint it checks; and it adds members as [RFC 0008](0008-membership.md) does.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0023` lists each decision whose topics name `rfc-0023`, with its date and its file.
