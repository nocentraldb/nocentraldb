# RFC 0019: Pairing a device through the relay: an account's pairing mailbox, and the fingerprint as words

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-593

This RFC lets a new device join an account with at most one scan and without text copied between devices. Both new ways go through the account's **pairing mailbox** at the relay. With one scan, a device of the account scans the new device's invitation and sends the answer through the mailbox, sealed to the new device. Without a scan, the new device leaves a pairing request in the mailbox, sealed so that only the account's devices open it; a device of the account shows it live and sends back two positions, the new device shows its fingerprint words at those two positions, the person types them into the account's device, and the answer comes back the same way. The RFC also shows the fingerprint as 32 words of the full digest beside RFC 0010's 60 digits, so that a person compares it more easily without comparing a shorter code ([The problem](#the-problem)).

It builds on the pairing of [RFC 0010](0010-accounts.md) and the relay protocol of [RFC 0007](0007-relay.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0019 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-12-01. Every choice it makes beyond the decided RFCs is decided as this text states it ([History](#history)). The fingerprint's words, the mailbox record and the relay's pairing mailbox on SQLite are built, in the 0.3 line (NOC-729, NOC-730). The mailbox on AWS, the sealed request and answer in the core, and both new ways to pair in both SDKs are built, in the 0.4 line (NOC-731, NOC-732, NOC-733). Of the [follow-up tickets](#follow-up-tickets), the guides are still open (NOC-918), and so are the changes this RFC makes to RFC 0009 (NOC-747) and RFC 0010 (NOC-725).

**At 0.1.** Not built. Release 0.1 pairs with two codes only, an invitation and an answer that the app carries between the devices, and shows fingerprints as 60 digits only.

**Out of scope.** A pairing invitation small enough for a dense QR code, which its own ticket measures (NOC-594). A statement signed by the account that tells an app's backend a device was admitted: NoCentralDB is not a sign-in factor for an app. A mailbox for invitations into spaces, which [RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members) did not take and this RFC does not change. A directory that finds an account by name or address: the app tells the new device which account it joins. The account fingerprint that `members.add` asks for keeps its digits in TypeScript; this RFC adds the words where pairing shows a fingerprint. Pairing in island mode, which the two codes keep doing.

## Summary

| Question | Answer |
| --- | --- |
| How does a device pair? | Three ways. The two codes of RFC 0010, unchanged. One scan, with the answer through the mailbox. A request through the mailbox without a scan, which the person confirms by typing the two fingerprint words the new device shows. |
| What is the pairing mailbox? | A place at the relay, one per account, keyed by the account's identity, where a device that is not yet a member waits for its answer, and leaves its request when it pairs without a scan. |
| How does the new device know the account? | The app gives it the account's identity, `db.account.identity` of an account device, for example from its own backend after the person signed in. The new device takes an answer only from that account. |
| How is the request sealed? | With HPKE to the account's mailbox key, an X25519 key every device of the account derives from the account key. The account key signs the mailbox key, so the new device checks it against the identity before it seals anything. |
| How is the answer sealed? | RFC 0010's pairing answer, sealed again with HPKE to the new device's agreement key. The account key inside stays sealed as RFC 0010 seals it. |
| Who reads the mailbox? | A device of the account that shows its certificate to the relay, while its app follows the mailbox or sends an answer. Agents do not. |
| Who may post? | Any connection the relay authenticates, one open request or wait per member, at most eight per mailbox; a member's new request or wait replaces its open one. |
| How long does a request live? | 10 minutes by the relay's clock, then the relay deletes it. |
| What does the person check? | With one scan, nothing more: the camera ties the pairing to the device in the person's hand. Without a scan, the account's device draws two positions after the request is posted and sends them through the mailbox; the new device shows only its fingerprint words at those positions, and the person types the two words into the account's device, which shows none. |
| What does the relay see? | That an account pairs a device, which member waits or asks, from which address, when, and whether it was answered, declined or lapsed. Not the request, not the answer, no key. |
| What are the words? | The 32 bytes of the fingerprint's SHA-256 digest, one word per byte from the PGP word list, shown in eight blocks of four. |

## The problem

RFC 0010 pairs a device with two codes: the new device shows its invitation, a device of the account reads it and shows its answer, and the new device reads the answer. On two phones, that is two scans. Where one device has no camera, or the two are not side by side, the person copies two texts between them by hand, through a channel the app must provide. An app that uses NoCentralDB asked for a pairing in which no text is copied: the new device asks, a device the person already holds shows the request, and the person confirms there.

That needs a place both devices reach before the new device is a member of anything. The relay is the one place every device of the account already reaches. RFC 0010 did not take a mailbox at the relay, because it needs new requests in RFC 0007 and tells the relay when pairings happen. This RFC takes that cost, beside the two codes, which stay as they are, and says plainly what the relay learns ([What the relay sees](#what-the-relay-sees)).

A relay that carries pairings could also try to pair a device of its own, and so does anybody who knows an account's identity. Where the person can scan, one scan of the new device's invitation settles it: the camera reads the keys from the screen of the device in the person's hand, and nobody can put another device's request in its place. Where the person cannot scan, the only check that a request comes from the person's own new device is its fingerprint. RFC 0010 already pairs a device by a full fingerprint where no scan is possible, and rules out a short code, which an attacker who draws keys until a short digest matches defeats. Sixty digits are slow to compare, and a person may skim them. So the SDK makes the person type two of the new device's words before it accepts, and the second part of this RFC shows the fingerprint as words, a different rendering of the full digest, not a shorter one.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Account, account key, identity, recovery key, account key statement | As in RFC 0010. The identity is the recovery key, 32 bytes, which `db.account.identity` gives in hexadecimal. |
| Member key, member id, member certificate, invitation | As in RFC 0003. |
| Pairing, pairing answer, member fingerprint | As in RFC 0010. |
| Pairing mailbox | The relay's store of one account's open pairing requests, waits and their answers, keyed by the account's identity. |
| Mailbox key | The X25519 key pair, derived from the account key, to which a new device seals its request. |
| Mailbox record | The mailbox key's public half, signed by the account key, with the account key statement that names that key. |
| Pairing request | A new device's invitation, sealed to the mailbox key, that the relay holds for 10 minutes. |
| Wait | A new device's notice to the relay that it waits for an answer from an account, without a request, after its invitation was scanned. |
| Follow the mailbox | What a device of the account does while its app watches for pairing requests: the relay sends it each request as it arrives. |
| Fingerprint words | The 32 words that show a fingerprint's full digest. |

## R1. A pairing mailbox per account

### Three ways to pair

| Way | What the person does | What proves it is the person's device | Does the account key pass the relay? |
| --- | --- | --- | --- |
| Two codes ([RFC 0010](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)) | Scans or copies the invitation, then the answer | The scan, or the full fingerprint compared | No. Works in island mode. |
| One scan, the answer through the mailbox | Scans the new device's invitation with a device of the account | The scan | Yes, sealed |
| A request without a scan | Types the two fingerprint words the new device shows into a device of the account | The typed words, at positions drawn after the request was posted | Yes, sealed |

The two codes stay as RFC 0010 defines them: they work without a relay, and the account key never touches it. The two new ways carry RFC 0010's invitation and answer through the relay, so RFC 0010's pairing, its answer format and its checks do not change. Where a camera and both devices are at hand, one scan is the safest of the new ways; a request without a scan is for a device that cannot be scanned.

### One scan, the answer through the mailbox

```ts
// On the new device: it shows its invitation as a QR code and waits for the answer.
const db = await nc.open({ model, lock, relay, pairing: "request" });
const invitation = await db.invitation();
const waiting = await db.account.waitForPairing({ identity });
showQrCode(invitation.toString());
const { notices } = await waiting.completed;           // the answer arrived and the pairing is complete

// On a device of the account, after the person scanned the code:
const { added, askAdmins } = await db.account.pairThroughRelay({ kind: "device", invitation: scanned });
```

1. **The new device** opens for pairing and draws its member key, as RFC 0010's first step does, connects to the relay and authenticates with its member key ([RFC 0007, "Opening a connection"](0007-relay.md#opening-a-connection)). It tells the relay that it waits for an answer from the account the app named, and shows its invitation as a QR code. It posts nothing to the mailbox: the account's devices see no request.
2. **A device of the account** scans the code. The camera reads the invitation from the screen of the device in the person's hand, so nobody can put another device's invitation in its place, and the person compares nothing.
3. **It runs RFC 0010's pairing** as `db.account.pair` does, in another order: it makes the answer and checks what `pair` checks, for an agent the spaces the person chose for it too. It seals the answer to the agreement key it scanned and sends it to the relay for the member id the scanned keys give, showing its certificate as a device that follows the mailbox does ([Who reads and who posts](#who-reads-and-who-posts)). Only once the relay took the answer does it add the new device to the spaces the account administers, or an agent to the spaces the person chose for it ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)).
4. **The new device** receives the answer, opens it, checks that its recovery key is the identity it waits for, and completes the pairing as `db.account.completePairing` does.

The new device needs the identity here too. It takes its answer from the relay, not from a screen, so without the identity it would take an answer from any account, the relay's own included, and what the person then writes on it would reach that account.

### A request without a scan

```ts
// On the new device:
const db = await nc.open({ model, lock, relay, pairing: "request" });
const request = await db.account.requestPairing({ identity });
const { words } = await request.challenged;             // the account's device drew two positions
show(words);                                            // the person reads these two words only
const { notices } = await request.completed;

// On a device of the account, while the app follows the mailbox:
const stop = db.account.pairingRequests().subscribe((requests) => {
  for (const r of requests) show(r.kind, r.postedAt);   // no words on this screen
});
// For the request the person chose: send two positions, then ask for the two words the new device shows.
await chosen.challenge();
const { added, askAdmins } = await chosen.accept([ask("first word"), ask("second word")]);
// or: await chosen.decline();
```

1. **The new device** opens for pairing, connects and authenticates, as above.
2. **It fetches the account's mailbox record** by the identity the app gave it, and checks it: the account key statement verifies under the identity, and the account key it names signed the mailbox key ([The mailbox key](#the-mailbox-key)). A record that does not hold is refused, and nothing is sealed.
3. **It seals its invitation** to the mailbox key and posts it ([The request and the answer](#the-request-and-the-answer)). The relay gives the request an id and a time at which it lapses. The new device shows no words yet: it waits for the account's device to choose the positions.
4. **A device of the account that follows the mailbox** receives the request, opens it with the mailbox key, and checks that the invitation it holds belongs to the member that posted it. Its app shows the request with the kind and the member id the invitation gives ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account), step 2) and when it was posted, and no words of its fingerprint.
5. **The account's device draws two positions.** When the app calls `challenge()` for the request the person chose, the SDK draws two different positions of the 32 fingerprint words at random and sends them to the relay for that request ([The challenge](#the-challenge)). The relay takes the first device's positions and no later ones, and passes them to the new device.
6. **The new device shows the two words** of its own fingerprint at those positions, and nothing else of it.
7. **The person types the two words,** in order, into two fields of the account's device. `accept` takes them and pairs only when both match the request's fingerprint words at the positions this device drew ([What the person checks](#what-the-person-checks)). An agent is confirmed the same way: the mailbox is not a channel the person trusts, since anybody may post to it.
8. **On accept,** the device builds RFC 0010's pairing answer as `db.account.pair` does, seals it to the new device's agreement key and hands it to the relay, which closes the request for the account's other devices. Only once the relay took the answer does the device add the new device to the spaces, which for an agent are the spaces the person chose for it, trying an add that fails again inside the call, as the one-scan way does. When the relay refuses the answer, the device declines the request and adds nothing.
9. **The new device** receives the answer, opens it, checks that its recovery key is the identity it asked for, and completes the pairing.

### The mailbox key

The new device has no key in common with the account, and the account's devices have no key to receive on as an account: the account key is an Ed25519 signing key, and each device's agreement key is its own. So every device of the account derives one X25519 key pair from the account key, under a context of its own:

```text
mailbox seed   = HKDF-SHA256(ikm = the account key's 32-byte Ed25519 seed, salt = none,
                             info = "nocentraldb/pairing-mailbox-key")                    32 bytes
mailbox key    = DeriveKeyPair(mailbox seed) of the HPKE KEM DHKEM(X25519, HKDF-SHA256)
                 (RFC 9180, section 7.1.3)
```

Every device of the account derives the same key, so the account has one mailbox key and the relay one record. A new account key, after a lost device, gives a new mailbox key, and the lost device's copy of the old one opens no request sealed to the new one. The mailbox key is derived, not converted: RFC 0003 did not take using one secret as an Ed25519 key and an X25519 key ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)), and an HKDF output under its own context string is an independent key, as RFC 0003 derives the recovery key from the recovery code.

The account key signs the mailbox key, so a new device that knows only the identity can check it:

```text
mailbox record (CBOR map, canonical)
├── 1 statement     map, the account key statement that names the account key and its number
├── 2 mailbox key   32 bytes, the mailbox key's X25519 public key
└── 3 signature     64 bytes: the account key that key 1 names signs
                    H("nocentraldb/pairing-mailbox" || canonical map of keys 1 and 2)
```

It follows RFC 0003's rule for every signed input, a context string of its own and a canonical map ([RFC 0003, "Formats of what keys sign and derive"](0003-keys-and-cryptography.md#formats-of-what-keys-sign-and-derive)). A device publishes the record when it starts to follow the mailbox; an Ed25519 signature is deterministic, so every device of the account publishes the same bytes for the same account key. The relay keeps the record with the highest statement number for each identity. A new device checks the statement against the identity, then the signature against the account key the statement names, and refuses the record otherwise. Only a request needs the record: in the one-scan way the new device seals nothing.

### The request and the answer

**The request** is the new device's invitation, version 2 or, for a database that links its own account, version 1 ([RFC 0003, "Invitation"](0003-keys-and-cryptography.md#invitation)), sealed with HPKE in base mode, the suite RFC 0003 uses for every key envelope:

```text
plaintext  = invitation length (2 bytes, big-endian) || invitation bytes || zero bytes up to 269 bytes
info       = "nocentraldb/pairing-request" || recovery key (32 bytes) || statement number (8 bytes, big-endian)
aad        = empty
sealed     = HPKE encapsulated key (32 bytes) || ciphertext and tag (285 bytes)                   317 bytes
```

The padding makes every request the same size, 269 bytes being the length field and the longest invitation pairing takes, so the relay cannot tell from the size whether a device or an agent asks, or whether a database links its own account. The `info` binds the request to the account and to the mailbox key it was sealed to. A device of the account that opens a request reads the invitation, refuses one whose version pairing does not take, and checks that the member id it derives from the invitation's two public keys is the member id the relay says posted it. One that does not match is declined, and never shown: a request that names another member than the one waiting for its answer would send that answer to the wrong device.

**The answer** is RFC 0010's pairing answer, the bytes of `ncdb-pair-1:` ([RFC 0010, "The pairing answer"](0010-accounts.md#the-pairing-answer)), sealed again to the new device's agreement key, which the invitation carries, the same way in both new ways:

```text
plaintext  = answer length (2 bytes, big-endian) || answer bytes || zero bytes up to 350 bytes
info       = "nocentraldb/pairing-answer" || recovery key (32 bytes) || new device's member id (32 bytes)
aad        = empty
sealed     = HPKE encapsulated key (32 bytes) || ciphertext and tag (366 bytes)                   398 bytes
```

350 bytes hold the longest answer, a device's with a link, so every answer has the same size too. A reader of a request or an answer refuses one whose length field points past its padded plaintext, or whose padding holds a byte that is not zero, as one that does not open: the SDK writes neither. The `info` names the member id, which both ways know before the answer is sealed: in the one-scan way there is no request, and a member waits for at most one answer at a time. For a device, the account key inside stays sealed to the same agreement key under RFC 0003's `info` label `"nocentraldb/account-key"`; the outer seal hides the certificate, the account key statement and the kind from the relay. The new device opens the answer, refuses one whose recovery key is not the identity it asked for or waits for with `invalidCertificate`, and completes the pairing with RFC 0010's checks.

**A decline** carries no bytes. The relay tells the new device that its request was declined, and the account's other devices that it is closed. A wait has nothing to decline: the account's devices never see it, and it lapses unanswered.

### The challenge

**The positions** are two different numbers from 1 to 32, in increasing order, which the account's device draws at random when its app calls `challenge()`, after the request was posted. They name two of the request's fingerprint words, counted from 1. A poster fixed its keys, and so all 32 of its words, when it posted; learning the positions afterwards does not let it change them.

**One challenge per request.** The relay takes the first device's positions for a request and refuses any later ones. From then on, only that member may answer or decline the request, and the account's other devices see it closed. Every new pair of positions would give a poster's keys another chance to match, so a request is never challenged twice.

**Three attempts.** The account's device that challenged a request takes at most three pairs of typed words for it. After the third pair that does not match, its SDK declines the request, and the new device learns that it was declined. A pair that does not match before that fails with `invalidValue`, whose error carries `position`, the first word that does not match, 1 or 2, and `triesLeft`, the pairs of words still allowed before the request is declined, 2 and then 1; in Rust `Error::position()` and `Error::tries_left()`.

**One invitation per request.** When the account's device draws the positions, it keeps the invitation it holds for that request id. It ignores a later request with the same id and other sealed bytes, and `accept` checks the typed words against the invitation it kept. It keeps that invitation and the positions across a restart, until the request closes; if it cannot restore them, it declines the request.

**In the clear.** The positions travel without a seal: they are not secret once the keys are fixed, and the account's device compares the typed words with the words at the positions it drew itself, never with positions the relay hands back. A relay that changes the positions on the way to the new device only makes the words differ, so that the request is declined after three attempts.

### Who reads and who posts

**Who follows a mailbox.** A device follows its account's mailbox only while its app follows `pairingRequests()`, or for as long as it sends an answer in the one-scan way, so a database that never pairs receives nothing. To follow it, the device shows the relay its member certificate with the account key statement it carries, and the mailbox record. The relay checks, from public data only: the certificate's member id is the connection's; its kind is a device; the statement verifies under the identity it names and the certificate under the account key the statement names; the statement's number is no lower than the highest the relay has seen for that identity, which it already keeps for admission ([RFC 0007, "What the relay checks"](0007-relay.md#what-the-relay-checks)); and the record's statement is the certificate's and its signature verifies. A lost device is therefore shut out once the relay has seen the next account key statement. An agent does not follow the mailbox: it holds no account key, so it could neither open a request nor answer one.

**Who may answer.** Only a connection that follows the account's mailbox may answer a request or send an answer to a member that waits for that account. A wait therefore receives no answer from a stranger, and the new device's check of the recovery key turns away any answer the relay itself might make up.

**Which accounts have a mailbox.** The relay keeps a mailbox record, and takes requests and waits, only for an account it already serves: one on its allowlist, one whose admission holds, or one with a member in a space the relay holds ([RFC 0015, "How the relay takes it"](0015-relay-admission.md#how-the-relay-takes-it)). A relay does not become a message store for accounts that have nothing on it.

**Who may post.** Any connection the relay has authenticated, since a new device is a member of nothing yet. The relay bounds what one poster and one mailbox can hold:

- **One open request or wait per member.** A member that posts a request or waits while it has a request or a wait open anywhere on the relay replaces it: the relay closes the open one and takes the new one. A replaced request closes with the reason `"replaced"`; a replaced wait, which the account's devices never saw, closes without one.
- **Eight open requests and waits per mailbox.** A ninth gets `rate_limited`, with the time until the oldest one lapses, and a request or wait that would replace one keeps it open. A replaced request or wait frees its place before the new one counts.
- **Fixed sizes.** A request is 317 sealed bytes and an answer 398; the relay refuses any other length with `malformed`.
- **The relay's own rate limits** on connections and messages apply, as for every request ([RFC 0007, "The errors"](0007-relay.md#the-errors)).

Member ids cost nothing to draw, so a poster that wants to can fill a mailbox's eight places for 10 minutes at a time, and the person sees requests they did not start. The limits bound the relay's storage and the number of prompts at once, not who prompts. Knowing the identity is no barrier either: every member of a space the account belongs to sees the account's certificates, and so its identity. What keeps a stranger out of the account is the scan, or without one the two words the person types from the new device's screen ([What the person checks](#what-the-person-checks)).

### How long a request lives

A request or a wait lives **10 minutes** from when the relay accepted it, by the relay's clock. Until then the new device may withdraw it, and a device of the account may answer it once, or decline a request. An answer is kept until the 10 minutes are over, so a new device whose connection dropped gets it when it asks again. The relay then deletes the request or wait and its answer, and deletes them at once when the new device withdraws or a device of the account declines. A new device whose request or wait lapsed without an answer may post or wait again.

Ten minutes leave the person time to take the device they already hold, open the app and scan or type the two words, and keep what is open at the relay little. The account's devices that followed the mailbox learn when a request closes, and why, so no device keeps showing a request another one answered.

### In the protocol

RFC 0007 gains these messages, numbered by its rule: key 1 the type, key 2 the request id where there is one, then the fields in the order listed ([RFC 0007, "The keys of each message"](0007-relay.md#the-keys-of-each-message)).

| Message | Direction | Keys after key 1 |
| --- | --- | --- |
| `mailbox` | member → relay | 2 req, 3 identity |
| `mailbox` | relay → member | 2 req, 3 identity, 4 mailbox record |
| `follow-mailbox` | member → relay | 2 req, 3 certificate, 4 mailbox record |
| `unfollow-mailbox` | member → relay | 2 req |
| `request-pairing` | member → relay | 2 req, 3 identity, 4 sealed |
| `wait-pairing` | member → relay | 2 req, 3 identity |
| `pairing-posted` | relay → member | 2 req, 3 request id, 4 until, 5 positions (absent until challenged) |
| `pairing-request` | relay → member | 3 request id, 4 member id, 5 posted at, 6 until, 7 sealed |
| `challenge-pairing` | member → relay | 2 req, 3 request id, 4 positions |
| `pairing-challenge` | relay → member | 3 request id, 4 positions |
| `answer-pairing` | member → relay | 2 req, 3 request id, 4 sealed (absent: declined) |
| `send-pairing` | member → relay | 2 req, 3 member id, 4 sealed |
| `pairing-answer` | relay → member | 2 req (absent when sent live), 3 request id, 4 sealed (absent: declined) |
| `pairing-closed` | relay → member | 3 request id, 4 reason |
| `pairing-status` | member → relay | 2 req, 3 request id |
| `withdraw-pairing` | member → relay | 2 req, 3 request id |

```text
a request without a scan
new device → relay   mailbox           {req, identity}
relay → new device   mailbox           {req, identity, mailbox record}
new device → relay   request-pairing   {req, identity, sealed}
relay → new device   pairing-posted    {req, request id, until}
device → relay       follow-mailbox    {req, certificate, mailbox record}
relay → device       ok                {req}
relay → device       pairing-request   {request id, member id, posted at, until, sealed}   each open request and each new one; a new one may come before the ok
device → relay       challenge-pairing {req, request id, positions}
relay → device       ok                {req}
relay → devices      pairing-closed    {request id, reason: "challenged"}                    to every other device that follows the mailbox
relay → new device   pairing-challenge {request id, positions}                               to each open connection of the poster
device → relay       answer-pairing    {req, request id, sealed}
relay → device       ok                {req}
relay → new device   pairing-answer    {request id, sealed}                                  to each open connection of the poster

one scan
new device → relay   wait-pairing      {req, identity}
relay → new device   pairing-posted    {req, request id, until}
device → relay       follow-mailbox    {req, certificate, mailbox record}
relay → device       ok                {req}
device → relay       send-pairing      {req, member id, sealed}
relay → device       ok                {req}
relay → new device   pairing-answer    {request id, sealed}
```

- **`follow-mailbox`** lasts as long as its connection, as a subscription does, or until `unfollow-mailbox`. The relay stores the record when it has none for the identity or the record's statement number is higher than the stored one's. One connection follows one mailbox. The relay lists the connection among the followers before it answers `ok` and replays the open requests, so that it misses no request posted in between. A new request may therefore reach the follower before the follow's `ok`, and the same request may arrive twice, live and replayed. A client keys requests by their request id. A replay of a request carries the same sealed bytes.
- **`request-pairing`** is refused with `unknown_mailbox` when the relay holds no record for the identity, since no device of the account could open the request. **`wait-pairing`** needs no record, since nothing is sealed to it, and is refused with `unknown_mailbox` only when the relay does not serve the account.
- **`challenge-pairing`** comes from a connection that follows the mailbox, for an open request, and carries the positions as an array of two unsigned integers, different, from 1 to 32, in increasing order; others are `malformed`. The first one takes the request for its member: the relay stores the positions and that member with the request, answers `ok`, sends `pairing-challenge` to each open connection of the poster and `pairing-closed` with `"challenged"` to the other connections that follow the mailbox. A request that already has positions refuses another `challenge-pairing` with `not_allowed`, its own member's included, and one that lapsed, was withdrawn or replaced, was answered or was declined gets `unknown_request`, as a late `answer-pairing` does. Following the mailbox again replays a challenged request only to connections of the member that challenged it.
- **`answer-pairing`** and **`send-pairing`** come from a connection that follows the mailbox, or are refused with `not_allowed`. An `answer-pairing` that carries an answer for a request no device challenged, or that answers or declines a challenged request from another member than the one that challenged it, is refused with `not_allowed` too. A decline of a request no device challenged is taken. `send-pairing` closes the open wait of that member for that account, and gets `unknown_request` when there is none. The first answer or decline closes a request; a later one gets `unknown_request`.
- **`pairing-status`** lets a new device that reconnected ask what became of its request or wait: the relay answers `pairing-posted` while it is open, with the positions once it was challenged, `pairing-answer` once it was answered or declined, and `unknown_request` once it lapsed, was withdrawn or was replaced, or when the connection's member did not post it.
- **`pairing-closed`** gives the reason as text: `"answered"`, `"declined"`, `"withdrawn"`, `"replaced"`, `"lapsed"` or `"challenged"`, the last one to the devices that did not challenge it. A wait is never shown to the account's devices, so it closes without one.
- **Delivery is best-effort,** as for live entries. A device that missed a request gets every open one again when it follows the mailbox again, and a new device asks with `pairing-status`.

The certificate in `follow-mailbox` is RFC 0003's canonical map, with the account key statement it carries. Sizes stay far below the 23 KiB of one message. RFC 0007's error table gains two codes:

| Code | When | What the member does |
| --- | --- | --- |
| `unknown_mailbox` | The relay holds no mailbox record for the identity, so no device of the account could open a request, or it does not serve the account. | The SDK reports it; the app pairs with one scan or the two codes. |
| `unknown_request` | The request id names no open request or wait this connection may answer or ask about, or the member id no open wait for the account: it lapsed, was withdrawn, replaced or answered, or another member posted it. | The SDK reports a lapsed request or wait; the new device may post or wait again. |

Every `pairingExpired` the SDK reports carries `reason`: `"lapsed"`, `"withdrawn"`, `"answered"`, `"notWaiting"` or `"replaced"`; in Rust `Error::reason()`. The new device reports `"withdrawn"` for a request or wait it withdrew, `"answered"` from `challenged` for a request answered before it learned the positions, and `"lapsed"` for any other that `pairing-status` no longer finds; a device of the account reports the reason of the request's `pairing-closed`, `"declined"` and `"challenged"` as `"answered"`, `"replaced"` as `"replaced"`, and `"lapsed"` when it does not know why the request closed; `pairThroughRelay` reports `unknown_request` as `"notWaiting"`.

`not_allowed`, `malformed` and `rate_limited` keep their meaning, for a certificate that does not pass the checks above, bytes of the wrong shape or length, and the limits above.

### In the backend

The checks run in the relay core, as every check does; a backend only stores ([RFC 0007, "The backend interface"](0007-relay.md#the-backend-interface)). The interface gains:

- **The mailbox record of an identity:** read it, and write it only when none is stored or its statement number is higher than the stored one's.
- **The open requests and waits of an identity:** write one only when the mailbox holds fewer than eight and its poster none, or when its poster holds a request or a wait, which the same step deletes and the count leaves out, in one conditional step, as the backend appends at the next position only if nobody else did; read the open ones; set a request's positions and the member that challenged it, only while it is open and has none; close one with its answer, its decline or its withdrawal, again only while it is open.
- **Which connections follow a mailbox,** beside the subscriptions a connection holds, and which connections a member holds, which the relay already finds for `added`.

**On AWS,** a table `pairing` holds the records, the requests and the waits, partitioned by identity, each request and wait with its until as a time-to-live attribute; the `connections` table records which mailbox a connection follows. The relay deletes a request or wait when it closes. DynamoDB deletes a lapsed item by its time to live within days, not at once, so the relay treats an item past its until as gone and deletes it when it next reads the mailbox. One pairing costs a few writes and a few Lambda invocations, well under a cent, and nothing while nobody pairs besides one read per ping; it changes nothing in the ceiling on the project's own relay ([RFC 0015, "Abuse and cost"](0015-relay-admission.md#abuse-and-cost)). DynamoDB's point-in-time recovery keeps the table's earlier states for 35 days, so a backup holds sealed requests and sealed answers for that long ([What the relay sees](#what-the-relay-sees)).

### In the SDK

Both SDKs gain these calls. The rest of pairing keeps its names ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)).

- **`db.account.waitForPairing({ identity })`**, on a database opened for pairing with a relay, tells the relay that this member waits for an answer from that account, and returns a `PairingWait` with `until`, `completed`, a promise of `{ notices }` that resolves once the answer arrived and the pairing completed, and `withdraw()`. The app shows the invitation of `db.invitation()` as a QR code beside it. `completed` rejects with `pairingExpired` when the wait lapses. A database holds one request or wait at a time: `waitForPairing` while a request or wait of this database is open, and `requestPairing` while a wait is open, fail with `notAllowed` before anything reaches the relay. In Rust, `db.account().wait_for_pairing(&identity)`, with `completed()` as an async method.
- **`db.account.pairThroughRelay({ kind, invitation, spaces })`**, on a device of the account, after the person scanned the new device's invitation, pairs it as `db.account.pair` does, an agent into the `spaces` chosen for it, sends the sealed answer through the relay, and returns `{ added, askAdmins }`. It fails with `pairingExpired` when the new device no longer waits, and with `unknownMailbox` when the relay does not serve the account. It refuses the chosen spaces as `db.account.pair` does, before it sends the answer. It adds the new device to the spaces only once the relay took the answer, so a code of a device that waits for no answer from this account makes nobody a member. When an add fails after the relay took the answer, the SDK tries it again inside the call, a few times and briefly apart. Only when it still fails does the call fail with that add's error; the app then runs `db.account.pair` with the same invitation, and for an agent the same spaces, without asking the person, and it adds the new member to the spaces it is still missing from. In Rust, `db.account().pair_through_relay(PairKind::Device, &invitation)`, and for an agent with spaces `db.account().pair_agent_through_relay(&invitation, &spaces)`, as `pair_agent` takes them.
- **`db.account.requestPairing({ identity })`**, on a database opened for pairing with a relay, fetches and checks the mailbox record, posts the request and returns a `PairingRequest` with its `until`, `challenged`, `completed` and `withdraw()`. **`challenged`** is a promise of `{ positions, words }` that resolves once a device of the account challenged the request: the two positions, counted from 1 and in increasing order, and the request's two fingerprint words at them, the only words the app shows. It resolves the same way when the new device asks the relay after a reconnect, and rejects as `completed` does when the request closes unchallenged. In Rust, `PairingRequest::challenged()` is an async method that gives a `PairingChallenge` with `positions()`, `[usize; 2]`, and `words()`, `[&'static str; 2]`. `completed` rejects with `pairingDeclined` or `pairingExpired`; an identity that is not 64 hexadecimal digits fails with `invalidValue` before anything reaches the relay, here and in `waitForPairing`, and a relay that holds no mailbox for it with `unknownMailbox`. In Rust, `db.account().request_pairing(&identity)`.
- **`db.account.pairingRequests()`**, on a device of the account, returns a report whose `current()` gives the open requests and whose `subscribe(listener)` follows them, as `db.sync()` does. The device follows the mailbox while the app subscribes, and stops when the last listener stops. Each request gives its `kind` (`"device"` or `"agent"`), its `memberId`, the id of the member that asks, as `members.list()` shows it once the member is added, its `postedAt` and `until`, `challenge()`, `accept(answers, { spaces })` and `decline()`, and neither its fingerprint nor its words: the account's device shows no words, so that the person can only type what the new device shows. A request another device challenged leaves the list. In Rust, `db.account().pairing_requests()` with `PairingRequests::subscribe()`, and `IncomingPairing::member_id()`, which returns a `MemberId`, `challenge()`, `accept(answers)`, `accept_agent(answers, &spaces)` and `decline()`.
- **`challenge()`** draws two different positions from 1 to 32, sends them to the relay for this request and resolves with them, in increasing order, once the relay took them; in Rust an async method that gives `[usize; 2]`. It keeps the invitation the device holds for this request: a later request with the same id and other sealed bytes is ignored, and `accept` checks against the invitation kept. The device keeps that invitation and the positions across a restart, until the request closes, and declines the request if it cannot restore them. It fails with `notAllowed` when the request already has positions, another device's or this one's from an earlier call, and with `pairingExpired` when the request is no longer open. The app need not show the positions: the new device shows the words in their order. **`accept(answers, { spaces })`** takes the two words the person typed from the new device's screen, in the order it shows them, and for a request of kind `"agent"` the spaces it joins, as `db.account.pair` takes them; in Rust `accept(answers)` and, for an agent with spaces, `accept_agent(answers, &spaces)`. It fails with `notAllowed` before `challenge()` resolved. When both match the request's fingerprint words at the positions this device drew, ignoring letter case and the spacing around a word, the SDK sends the answer, adds the new device once the relay took it, and returns what `db.account.pair` returns, `{ added, askAdmins }`; when the relay refuses the answer, it declines the request, adds nothing and fails with `pairingDeclined`. A word that does not match fails with `invalidValue`, naming which of the two it is, first or second, never a word, and the request stays open for a corrected answer, up to three pairs of words: the third pair that does not match declines the request and fails with `pairingDeclined`. `accept` borrows the request in Rust rather than consuming it. There is no accept without answers. This follows how the recovery code is confirmed ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code); 2026-11-23, NOC-502).
- **`nc.fingerprintWordList(position)`** gives the 256 words that may stand at a position of a fingerprint, from 1 to 32, in the order of the bytes they show: the two-syllable list at odd positions, the three-syllable list at even ones. An app offers them to complete a word as the person types it. A position outside 1 to 32 fails with `invalidValue`. In Rust, `nocentraldb::fingerprint_word_list(position)`, which gives `Result<&'static [&'static str; 256], Error>`.
- **No account key, no key bytes** reach the app on either side. The app handles an identity, which is public, an invitation, which is public, and the fingerprints and words it shows.

The new device needs the identity in both new ways. NoCentralDB has no directory ([RFC 0010, "What this does not do"](0010-accounts.md#what-this-does-not-do)), so the app provides it: an app whose backend stores `db.account.identity` when a person's first device signs up can hand it to a new device after the person signs in there. An app with no backend pairs with the two codes. A device of the account may also show the identity as a QR code for the new device to scan, as when a phone joins through a desktop whose camera cannot read the phone's screen: the new device requests pairing with the identity it read, and the person types its two words on the desktop as in any request without a scan. The identity is public and a code anyone can show carries one, so the app on the new device checks that the identity it read is the account of the person signed in there before it requests pairing.

### What the person checks

**With one scan,** the person checks nothing more. The camera reads the invitation from the new device's screen, so the account's device pairs exactly the device in the person's hand, and the new device takes an answer only from the account the app named. A request someone else posted plays no part: the one-scan way never reads one.

The relay takes the answer only while the scanned member waits for this account, and the account's device adds nothing before that. This stops a code scanned by mistake, such as another person's device or an old screen: the call fails with `pairingExpired`, and nobody became a member. It does not stop a code someone planted for a device of theirs that also waits, since any authenticated connection may wait for any account it names. Against that, only the scan itself protects: the person scans the screen of the device in their hand.

**Without a scan,** the account's device draws two positions after the request was posted, the new device shows its own words at them, and the person types those two words into the account's device, which pairs only when they match the chosen request's words at the same positions. The account's device shows no words, so the person can only type what the new device shows, and has to look at it to accept at all; a request the relay or a stranger posted is not accepted with one tap. Two words are about 16 bits of the full fingerprint. A poster fixed its keys before the positions were drawn, so it cannot draw keys to match them, and passes only when its fingerprint happens to share the words at both positions with the device in the person's hand: a poster that sees that device's public keys, as the relay does when it authenticates it, can draw keys until its fingerprint shares some words with the real one, for example six of them after a few hundred million draws, which pass about one challenge in thirty. One challenge per request and three attempts keep each request at one such chance. The full fingerprint is compared in neither screen: what fully proves that a request came from the device in the person's hand is a scan, or the two codes with the full fingerprint compared on both screens, as RFC 0010 shows it under a waiting device's invitation (2026-11-13, NOC-288). For a database that links its own account, the invitation's fingerprint is its old account's, as with the two codes.

**After a pairing,** the person can confirm on a device they trust that it and the new device hold the same account. Every device of the account gives the account's fingerprint, `db.account.fingerprint()` and `db.account.fingerprintWords()`, in Rust `Account::fingerprint()`; the app shows it on the new device, and the trusted device checks the words the person types from it with `db.account.fingerprintWordsMatch`, in Rust `Account::fingerprint_words_match`, so the app does not index the words itself ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)). The app picks at least 3 positions at random at the moment it checks, never fixed or reused ones. As with the two words of `accept`, a few words check only part of the fingerprint; the whole fingerprint compared on both screens is the full check.

### Options not taken

- **Leaving out the one-scan way.** A person who can scan would pair with the two codes, and one who can scan only once, or does not want to copy the answer back, would fall back to a request and its typed words, which prove less than a scan.
- **An answer the new device takes from any account,** in the one-scan way, with no identity. The relay could pair the new device into an account of its own, and what the person writes there would reach it.
- **A secret in the QR code** that the answer must carry, in place of the identity. It changes RFC 0003's invitation, and the identity the app already gives does the same.
- **Positions fixed in advance or derived from the request,** such as always the first two words, which would need no message back to the new device. A poster that sees the new device's keys would draw about 65,000 keys until its own matched at those two positions, which takes seconds.
- **Positions the account's device names to the person, with all 32 words on the new device and the full fingerprint on both screens.** It needs no message back, but the new device shows 32 words, numbered, and the person finds the two among them.
- **Positions sealed to the new device.** They are not secret once the keys are fixed, and the account's device checks the words against its own positions, so a seal would add an HPKE label and hide nothing that matters.
- **A new challenge for the same request,** from another device or after wrong words. Each new pair of positions would give the poster's keys another chance to match.
- **No limit on attempts.** Guesses at the words would add up on one request.
- **An accept with one tap,** or `challenge()` offered beside it. An app could still skip the check, which is what confirming the recovery code does not allow either (NOC-502). Nor were no typed words at all, with the comparison left to the person alone.
- **Typed digits,** two blocks of five, in place of two words. A block of five digits is easier to misread than a word, and the word list lets the app complete what the person types.
- **A mailbox keyed by a hash of the identity.** It hides nothing: the relay sees every certificate, and with it every identity, and can compute the hash.
- **Requests in the clear.** An invitation holds only public data, and the relay sees the poster's public keys when it authenticates. Sealing still hides the kind, whether a database links another account, and the answer's certificate and statement, at the cost of one HPKE seal per message.
- **One mailbox key per device,** each device publishing a record of its own and the new device sealing to each. The relay would choose which records to hand out, every device would publish and renew its own, and a request would grow with the devices. One key derived from the account key needs one record per account.
- **An agreement key in the account key statement.** It changes the statement's format, and so every certificate, invitation and pairing answer that carries one ([RFC 0010, "The account's identity"](0010-accounts.md#the-accounts-identity)).
- **Converting the account key into an X25519 key.** One secret in two protocols, which RFC 0003 did not take for the member key.
- **A short code typed on the account's device in place of the fingerprint, or a password-authenticated key exchange through the mailbox.** A short code alone is what RFC 0010 rules out and the request for this RFC asked not to have; the two typed words name positions the poster did not know when it fixed its keys, and the two codes keep the full fingerprint for a person who wants to compare it. A PAKE crate whose audit we would first have to establish is what RFC 0010 did not take.
- **Posting only with a token an app's backend signs,** as an admission is signed ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)). It keeps strangers from posting to a relay that has admission keys, but not members who share a space with the account, and the typed words decide what a token would. It would also make the mailbox depend on an app's backend. It can come later on top of this design.
- **A mailbox for any account,** with no rule on which accounts the relay serves. Any account anybody draws could then store records at the relay.
- **Adding the new device to the spaces before sending the answer,** as `db.account.pair` adds them before the app hands its answer over. A code scanned by mistake would make a stranger's device a member of every space the account administers, and the app would have to remove it with the recovery code.
- **Asking the relay first whether the scanned member waits,** then pairing and sending. It needs a message the protocol does not have, and the wait can still lapse between the question and the answer, which leaves the member added.
- **Fewer messages,** without `pairing-status` and `withdraw-pairing`. A new device that lost its connection after the person accepted would lose the answer, and the person would have to accept again.
- **No padding.** The size would tell the relay the kind and whether a link is under way.
- **Every device following the mailbox whenever it is connected.** The relay would learn which devices of each account are online with no pairing under way, and every app would receive requests it never asked for.
- **Lifetimes of 2 minutes with four places, or 1 hour with sixteen.** Two minutes is short for a person who has to find their other device; an hour keeps requests and answers at the relay six times longer, and a full mailbox stays full longer.
- **A notification to the account's devices through a platform push service.** It adds a service that learns when pairings happen; a device that does not follow the mailbox sees no request, and the app may ask the person to open it.

## R2. The fingerprint as words

### The form

A fingerprint is a SHA-256 digest, 32 bytes ([RFC 0010, "The fingerprint"](0010-accounts.md#the-fingerprint)). Its words show all 32 bytes, one word per byte, from the **PGP word list**: two lists of 256 English words, one of two syllables for the bytes at even offsets and one of three syllables for the bytes at odd offsets. The list was published in 1995 for reading digests aloud over a voice channel, its words were chosen to sound different from each other, and PGP and ZRTP ([RFC 6189](https://www.rfc-editor.org/rfc/rfc6189)) use it to compare fingerprints and short authentication strings. Two lists that alternate catch the mistakes people make reading a long sequence: two words swapped, a word repeated, a word left out.

```text
fingerprint words: byte 0 from the two-syllable list, byte 1 from the three-syllable list, and so on,
                   32 words in the order of the digest's bytes, shown in eight blocks of four
for example:       the bytes E5 82 94 F2 E9 A2 27 48 ... read
                   topmost Istanbul Pluto vagabond   treadmill Pacific brackish dictator   ...
```

The words are a second way to show the same digest, not a shorter one: they carry all 256 bits, where the 60 digits carry about 199. Every fingerprint, the account's and a member's, has both forms, the same on every platform and in both SDKs; where the person compares a fingerprint, with the two codes or for a new account in `members.add`, they compare one of them, the same form on both screens, and keep RFC 0010's rule that a person compares the whole fingerprint. A request without a scan shows only two of a fingerprint's words, on the new device, for the person to type ([What the person checks](#what-the-person-checks)). The list is committed beside the RFC's vectors with its SHA-256, so that both SDKs read the same 512 words.

**Not the recovery code's list.** RFC 0010 shows the recovery code as twelve words of the BIP-39 English list, and chose digits for the fingerprint so that people would not confuse the two. The PGP word list is another list. 58 of its 512 words are also BIP-39 words, 41 of the two-syllable ones and 17 of the three-syllable ones, so a fingerprint holds about four of them on average. A fingerprint is always 32 words in eight blocks, written with the list's own capitals; the recovery code is twelve words. Both are asked back two words at a time, the code when the person stored it and a fingerprint when the person accepts a request, so an app names which one it asks for, and the texts of the SDK call one the recovery code and the other the fingerprint.

### Where it shows

- **Rust:** `Fingerprint::words()` returns `[&'static str; 32]`. `Display` keeps the digits.
- **TypeScript:** where the SDK returns a fingerprint for pairing, it returns its words beside it: the invitation that `db.invitation()` returns gains `fingerprintWords`, `db.account.pairingFingerprintWords(invitation)` gives the words `db.account.pairingFingerprint(invitation)` gives as digits (NOC-583). The mailbox's request objects carry neither: a new device's request gives the two words its challenge names, and a request on the account's device gives none.
- **Both SDKs** give the 256 words that may stand at each position, for an app that completes what the person types: `nc.fingerprintWordList(position)` and `nocentraldb::fingerprint_word_list(position)` ([In the SDK](#in-the-sdk)).
- **The account's own fingerprint:** `db.account.fingerprint()` and `db.account.fingerprintWords()` in TypeScript, `Account::fingerprint()` in Rust, give it in both forms (NOC-994).
- The fingerprint an app passes to `members.add` stays the digits, which is what it matches.

### Options not taken

- **The BIP-39 list.** RFC 0010 rules it out, because people would confuse the fingerprint with the recovery code.
- **Fewer words.** A shorter code is what an attacker defeats by drawing keys until it matches, as RFC 0010 says of a short digest; the request for this RFC asked for the full digest.
- **25 words, the digits' strength.** It would compare 200 bits, the 60 digits' strength, with seven words fewer, but it is not the full digest, and two forms of one fingerprint that cover different bits are harder to explain.
- **Emojis,** 43 symbols from the 64 of the Matrix protocol's list for short authentication strings, each holding 6 bits. They read the same in every language, but platforms draw the same emoji differently, so a person compares two pictures that differ when the fingerprints match, and 43 of them is a long row to compare. Nor both words and emojis, which would ship two lists, and let two apps pick forms that cannot be compared.
- **Our own list,** the PGP word list with the 58 shared words replaced. Nobody else uses it, and nobody has measured how its new words sound against the others.
- **A single list, such as Bytewords,** one four-letter word per byte. It does not catch two words swapped.
- **Hexadecimal,** 64 characters. Harder to read aloud than words or digits, as RFC 0010 says of 16 bytes in hexadecimal.

## What the relay sees

The relay reads no request and no answer and holds no key that opens either. Stated plainly (principle 4), it learns:

- **That an account pairs through the mailbox:** its identity, its mailbox record, which is public, and which of its devices follow the mailbox or send answers, when and from which network address. The relay already knows the account's devices from their certificates; following shows when the person's app watches for a pairing.
- **For each request and each wait:** the identity it is for, the member id that posted it and that member's public keys, its network address, when it was posted, and whether it was answered, declined, withdrawn, replaced or lapsed, and when. Every request and every answer has the same size, so the relay does not learn the kind or whether a database links its own account. It does learn which of the two new ways a pairing took, a wait being the one-scan way.
- **Which device of the account challenged a request, and the two positions it drew,** which name two of the words without giving them; the relay already holds the poster's public keys, from which anybody computes its words.
- **Which device of the account answered or declined.**
- **Pairings that did not happen.** A declined or lapsed request or wait shows an attempt, which pairing with two codes never shows the relay.
- **When the new device joins,** earlier than before: with the two codes, the relay learns of a pairing when the account space changes ([RFC 0010, "What the relay learns"](0010-accounts.md#what-the-relay-learns)); with the mailbox, at the request or wait, before the new device is a member of anything, together with its network address.

The server the relay runs on sees all of that, as RFC 0007 says for everything else the relay learns ([RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees)). The relay's logs hold identities, request ids, member ids, sizes and times, never a sealed request, a sealed answer or a record's bytes. Backups hold sealed requests and answers for as long as they are kept: 35 days of point-in-time recovery on AWS.

**The account key passes through the relay, sealed.** With the two codes it never does. In both new ways, a device's answer carries the account key sealed to the new device's X25519 key, inside a second seal to the same key, so the relay and its backups hold it as ciphertext. v1 is not post-quantum ([RFC 0003, "Not post-quantum in v1"](0003-keys-and-cryptography.md#not-post-quantum-in-v1)): someone who records that ciphertext today could open it once a quantum computer can break X25519, and would then hold the account key as it was at that pairing. An account whose person wants to avoid that pairs with the two codes.

## What this does not do

- **Without a scan, it does not prove by itself that a request is the person's own.** Anybody who knows the account's identity can post one, including every member of a space the account shares, and the relay. The two typed words make the person read the new device's screen, at positions drawn after the request was posted, but check about 16 bits, and a poster that sees the new device's public keys can draw keys whose fingerprint shares words with the real one. Neither screen shows the whole fingerprint: one scan, or the two codes with the whole fingerprint compared, is what proves it. With one scan, a stranger's request plays no part.
- **It does not stop a flood of prompts.** Eight open requests and waits per mailbox and one per member bound what the relay holds, but member ids are free, so a poster can keep a mailbox full.
- **It does not work without the relay.** In island mode, or on a relay that does not serve the account, the two codes remain.
- **It does not stop the relay from withholding.** The relay can drop a request, a wait, an answer or a record, or tell a new device that its request was declined. It cannot forge an answer, which the account key signs, nor read one.
- **It does not shut out a lost device the relay has not yet heard about.** Until the relay sees the account's next account key statement, a lost device can follow the mailbox and open requests sealed to the mailbox key it derives. It already holds the account key, with which it could pair any device of its own.
- **A relay that serves an older mailbox record** can let a lost device that kept the older account key answer a new device. The new device then holds a retired account key and a certificate that members who learnt the newer statement refuse.
- **Words do not make comparing quicker than reading.** Thirty-two words are fewer things to compare than sixty digits, but a person still has to look at all of them.
- **Not post-quantum,** and the account key crosses the relay sealed, as [What the relay sees](#what-the-relay-sees) says.

## Agreement with GENESIS.md

- **Principle 1, the relay never reads content.** Requests and answers are sealed with HPKE to keys the relay does not hold, and the account key inside an answer stays sealed to the new device as RFC 0010 seals it.
- **Principle 4, say plainly what it does not do.** [What the relay sees](#what-the-relay-sees) lists the new metadata, and [What this does not do](#what-this-does-not-do) the limits, the account key crossing the relay and what two typed words check included.
- **Principle 5, developers do not handle keys.** The app handles an identity and an invitation, which are public, and fingerprints it shows.
- **Principle 7, one core.** The mailbox and the words are the core's, natively and in the browser.
- **Never invent cryptography.** HKDF-SHA256, HPKE's DeriveKeyPair and base mode, Ed25519 signatures with a context string and a canonical map, and SHA-256, as RFC 0003 uses them, with RFC 0003's crates. The mailbox key and its two seals are new uses of these, and belong in the paid audit of our combination that RFC 0003 plans before 1.0. The words are a published list, used as a rendering only, and the two typed words are a check of the person's attention, not a protocol.
- **Never add a hidden reader.** The mailbox reads nothing; the new device joins as a visible member, as with the two codes.
- **Conflicts.** None with GENESIS.md.

## Changes to the decided RFCs

Each change is written into that RFC's text in its own pull request, as [How a decided RFC changes](README.md#how-a-decided-rfc-changes) says:

- **RFC 0003:** the mailbox seed and key, the mailbox record, and the `info` labels `"nocentraldb/pairing-request"` and `"nocentraldb/pairing-answer"` join "Formats of what keys sign and derive"; the fingerprint's words join "Account fingerprint".
- **RFC 0007:** the messages and the two error codes of [In the protocol](#in-the-protocol), the checks of [Who reads and who posts](#who-reads-and-who-posts) in "What the relay checks", the mailbox's metadata in "What the relay sees", the interface of [In the backend](#in-the-backend), and the table `pairing` on AWS.
- **RFC 0009:** `waitForPairing`, `pairThroughRelay`, `requestPairing`, `pairingRequests` with `challenge()` and `accept(answers)`, the agent's `spaces` in `pairThroughRelay` and `accept`, with `pair_agent_through_relay` and `accept_agent` in Rust, `challenged` and `PairingChallenge`, `pairingFingerprintWords`, `fingerprintWords`, `Fingerprint::words()`, `fingerprintWordList` and the errors `pairingDeclined`, `pairingExpired` and `unknownMailbox` join "Accounts and devices", "Errors" and "Public names".
- **RFC 0010:** pairing gains the two new ways beside the two codes; step 2 of "Adding a device or an agent to an account" confirms a device through the mailbox without a scan by the two words at positions the account's device drew, and its short-code sentence is narrowed to "A short code shown on both screens does not confirm a device."; "Pairing the same member again" says that answering first and adding afterwards was not taken for `pair`, and that both ways through the relay do it: with one scan, an add that still fails makes the call fail and the app pairs again; through the mailbox, the device keeps the add and tries it again on its next open and connection; the sentence that a mailbox at the relay was not taken becomes what this RFC decides; "What the relay learns" gains the mailbox; "The fingerprint" gains the words, and its sentence against words names the recovery code's list.

## Follow-up tickets

Each is its own build ticket, test first:

- **The fingerprint's words** in the core and both SDKs, with the word list and test vectors under `docs/rfc/vectors/`, which both SDKs check. It depends on nothing else here.
- **The mailbox key and the seals** in the core: the derivation, the record, the request and the answer, with vectors.
- **The relay:** the messages, the checks, the limits and the lifetime in the relay core, the SQLite backend and the AWS backend with its table, and the backend test suite.
- **The SDKs:** `waitForPairing`, `pairThroughRelay`, `requestPairing` and `pairingRequests` with the typed words in both SDKs, and end-to-end tests that pair a device through a relay in both new ways.
- **The challenge:** `challenge-pairing`, `pairing-challenge` and the positions in `pairing-posted` in the relay core, both backends and the backend test suite; then `challenge()`, `challenged`, the three attempts and `fingerprintWordList` in both SDKs, with end-to-end tests in which the new device shows only the two words.
- **The guides:** how an app hands the identity to a new device, how it shows the invitation for one scan, and what its screens must show and ask for a request without a scan.

## How this RFC is tested

The RFC tests in `scripts/` check this file's form: its status and what 0.1 builds, its links and the headings they name, its terms against the glossary, and its record. The design is tested when it is built, by the tickets above.

## How this RFC relates to the others

It carries [RFC 0010](0010-accounts.md)'s invitation and pairing answer through the relay of [RFC 0007](0007-relay.md), adding messages, checks and a table to it; it derives and seals with [RFC 0003](0003-keys-and-cryptography.md)'s primitives and adds formats to it; it serves only the accounts a relay admits under [RFC 0015](0015-relay-admission.md); it adds calls to [RFC 0009](0009-sdk-api.md); and it shows the fingerprints of RFC 0010 in a second form.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0019` lists each decision whose topics name `rfc-0019`, with its date and its file.
