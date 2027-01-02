# RFC 0007: The relay protocol and its AWS backend

REQUEST FOR COMMENTS · NOVEMBER 2026 · ticket NOC-13

This RFC defines the relay: the protocol members use to push and pull a space's changes and to follow them live, the checks the relay runs before it appends a change, the interface every relay backend implements, and the first backend, serverless on AWS with DynamoDB and S3.

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page), and uses the change, the log and the cursor of [RFC 0002](0002-change-and-log-format.md) without redefining them; [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. The protocol, the relay core and the SQLite backend for local runs are built in `crates/ncdb-relay`. The AWS backend is built in `crates/ncdb-relay-aws` and `crates/ncdb-relay-lambda`, with its infrastructure in `infra/aws`, and deployed in the account NoCentralDb-Prod ([Deploying the relay to AWS](../relay-deploy.md)). The Postgres backend is not built, nor are changes exchanged directly between members in island mode, nor compaction, whose error is only reserved. Stored files ([Stored files](#stored-files)) are not built.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0007: The relay protocol and its AWS backend](https://github.com/nocentraldb/nocentraldb/discussions/147), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

GENESIS.md reserves the wire format for the owner, and anything that writes to AWS or raises the bill; the owner decided what this RFC says about each. Each choice below says why it was made and, where a reader would ask, which options were not taken.

## What this RFC does not cover

- **The bytes of a change and of the log.** RFC 0002. This RFC moves frames as opaque bytes, except for the header fields the relay reads.
- **Cryptography and keys.** [RFC 0003](0003-keys-and-cryptography.md). This RFC uses the member key to authenticate a connection, with its own context string, and invents no primitive. The protection of the person-key store and the key that authenticates a connection are RFC 0003's, in [The person key](0003-keys-and-cryptography.md#the-person-key) and [The member key](0003-keys-and-cryptography.md#the-member-key), because they are key handling.
- **Membership rules and roles.** Who may add or remove whom is [RFC 0008](0008-membership.md). The relay applies those rules, from the same code the members run; this RFC only says where.
- **Compaction and the archive.** A later RFC. This RFC reserves the error a member gets when its cursor points before a compacted range.
- **Finding members in island mode.** How two members on one network find each other is a later RFC. This RFC says which messages they exchange once connected.
- **Moving a space from one relay to another.** Use case 5 leaves it open, and so does this RFC; [Island mode](#island-mode) says what already works.
- **What a pairing request and answer hold.** [RFC 0019](0019-pairing-through-the-relay.md) gives the mailbox key, the mailbox record and the sealed bytes. This RFC carries them ([The pairing mailbox](#the-pairing-mailbox)).
- **Adapters**, such as the EventBridge adapter of use case 7. An adapter is a member of the space, not part of the relay.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| Relay | The service that stores each space's log of changes and hands it out. It holds no key that decrypts content. |
| Backend | The storage a relay runs on: SQLite, Postgres, or DynamoDB with S3. |
| Member, space, change, header, payload, frame | As in RFC 0002. |
| Membership entry, key envelope, key chain entry, shred entry, person-key store | As in RFC 0003. All but the person-key store are control changes (RFC 0002, kind 1). |
| Position | RFC 0002's relay position: a dense integer per space, 1, 2, 3, ..., in the order the relay accepted the changes. |
| Cursor | A position. "After cursor p" means the changes at positions p + 1 and up. |
| Head | The highest position in a space's log on the relay; 0 for an empty log. |
| Relay epoch | A random 16-byte id of the relay's current history. Positions are valid only within one epoch. The relay draws a new epoch whenever its stored log may have lost appends, such as after a restore from backup. |
| Connection | One authenticated session between a member and the relay. |
| Uploader | The member whose connection pushes a change. Often the author, but any member may forward another member's change. |

## The relay in one page

- **The relay is a transport, not the truth.** Every member holds the full log. The relay appends changes in the order it accepts them, numbers them densely, and hands them out after a cursor. Members decide what a space contains; the relay decides nothing about content.
- **One connection, three things to do.** A member opens one connection, proves which member key it holds, and then pushes changes, pulls from a cursor and subscribes to spaces, all over the same connection.
- **Every check uses public data.** The relay checks that a frame is well-formed, that its signature is valid for the author's public key, and that the author and the uploader are members. Public keys and membership come from control changes in the log, which are signed but not encrypted. No check needs a key that decrypts anything.
- **Backends are interchangeable.** All checks live in one relay core. A backend only stores: it appends at the next position if nobody else did, reads a range, keeps the membership table, and puts a person-key record only if the stored record is still the one the core checked it against. SQLite, Postgres and DynamoDB with S3 all implement the same interface and pass the same test suite.
- **On AWS, it costs nothing while nobody writes.** API Gateway WebSockets, Lambda, DynamoDB and S3. A small team pays about 10 dollars a month. 1,000 agents that each read 1,000 times a minute pay nothing for the reads, because reads are local; their writes cost about 800 dollars a month at one write per agent per minute.
- **Without the relay, members keep working.** Writes go into the local log at once. On reconnect, a member pulls what it missed and pushes what the relay has not confirmed. The relay recognises changes it already holds by their ids. A relay restored from a backup announces a new epoch, so no member trusts a position the restore undid.

## The protocol

### Transport and encoding

A member talks to the relay over one **WebSocket** connection (RFC 6455) with TLS. Every message is one CBOR map, encoded with RFC 0002's deterministic profile, and travels as its standard base64 (RFC 4648, with padding) in one WebSocket text frame, in both directions and to every relay (2026-11-15, NOC-338, option A, variant b: no message over 32 KB). A message's key 1 names its type, and key 2 holds a request id that the member chooses, so that answers can arrive out of order. Messages the relay sends on its own, such as new entries for a subscription, carry no request id. [The keys of each message](#the-keys-of-each-message) gives every field its key.

WebSockets work in every browser we target, natively on every platform, and through API Gateway on AWS, so the same protocol runs everywhere (principle 7): one channel and one authentication. HTTP requests for push and pull, with server-sent events for subscriptions, were not taken: two channels to authenticate and keep in step, and server-sent events carry only text, so frames would need base64. gRPC was not taken: browsers cannot open a bidirectional gRPC stream, so the web SDK would need a proxy and a second protocol. WebTransport was not taken: it is not available in every browser we target, and not on API Gateway.

**Where TLS ends.** A self-hosted `ncdb-relay` binds only to the loopback interface, and a proxy on the same host, such as Caddy or nginx, terminates TLS and forwards to it. On AWS, API Gateway terminates TLS.

**Text frames, because API Gateway refuses binary ones.** AWS documents: "API Gateway WebSocket APIs don't currently support binary frames in incoming message payloads. If a client app sends a binary frame, API Gateway rejects it and disconnects the client with code 1003", and suggests base64 in a text frame instead ([Binary media types for WebSocket APIs](https://docs.aws.amazon.com/apigateway/latest/developerguide/websocket-api-develop-binary-media-types.html)). Every relay and every member use the same encoding, so that there is one protocol and backends stay interchangeable. Base64 makes a message a third larger. Binary frames toward every relay but AWS's were not taken: two encodings of one protocol. Leaving API Gateway for a container behind a load balancer was not taken: a larger change to the AWS backend and its cost, for frames alone.

**No message is over 32 KB.** AWS's quotas for WebSocket APIs are a frame of at most 32 KB and a message of at most 128 KB, with the note: "Because of the WebSocket frame-size quota of 32 KB, a message larger than 32 KB must be split into multiple frames, each 32 KB or smaller. This applies to `@connections` commands. If a larger message (or larger frame size) is received, the connection is closed with code 1009" ([Amazon API Gateway quotas for configuring and running a WebSocket API](https://docs.aws.amazon.com/apigateway/latest/developerguide/apigateway-execution-service-websocket-limits-table.html)). AWS does not document whether API Gateway joins a member's continuation frames into one message for the integration, nor as which frame type, text or binary, the data of a `PostToConnection` reaches the member, nor what a post above 32 KB becomes; and a browser's WebSocket cannot send one message as several frames. So no message, in either direction, is larger than one frame: a message is at most **23 KiB**, 23,552 bytes, whose base64 is 4 × ⌈23,552 / 3⌉ = 31,404 characters, under 32 KB whether AWS counts 32,000 or 32,768 bytes. Nothing is split, so the design depends on none of what AWS leaves unsaid, and a member reads a message from a text frame or, should API Gateway deliver a post as one, from a binary frame that holds the same base64. Splitting a message into frames of at most 32 KB was not taken: WebSocket continuation frames rest on behaviour AWS does not document and that a browser cannot produce, and chunks with a header of their own would reach the Lambda function as separate invocations, which would have to keep the parts of a message between them.

**Limits that hold on every backend.** A message is at most 23 KiB before base64, so that every relay has the limit that API Gateway's frames set, and a protocol that behaves differently by backend would make backends not interchangeable. A change whose frame does not fit into one message, more than 22 KiB, travels through an upload (see [Large changes](#large-changes)), and an entry whose frame does not fit comes as a download URL. A push carries at most 32 changes, and fewer when they do not fit into one message. These numbers are protocol constants, announced in the `welcome` message, so that a future relay can raise them. Limits per backend were not taken: a member would behave differently by backend.

### The keys of each message

The sections below write a message with its field names, such as `push {req, space, frames}`, for reading. On the wire every field has an integer key, by one rule:

- **Key 1** holds the message's type, as text: `"push"`, `"pushed"`, `"error"`.
- **Key 2** holds the request id. Key 2 is absent when a message has none: `hello`, `challenge`, `auth`, `welcome`, `added`, `entries` sent live for a subscription, and `pairing-request`, `pairing-challenge`, `pairing-closed` and `pairing-answer` sent live ([The pairing mailbox](#the-pairing-mailbox)).
- **Every other field** takes the keys 3, 4, … in the order this RFC lists it in the message.
- **A nested map**, such as a push result or a log entry, numbers its fields from 1, in the order this RFC lists them.
- **Message types and error codes are text**, never numbers.

One rule a reader derives from the RFC gives compact CBOR, in the same shape as the error map. Text keys for every field, such as `"space"` and `"frames"`, were not taken: easier to read in a capture, but larger in every message and unlike the error map. Numbers picked by hand for each message, with gaps for future fields, were not taken either: CBOR maps already grow by adding keys at the end, and hand-picked numbers leave more to review.

| Message | Direction | Keys after key 1 |
| --- | --- | --- |
| `hello` | member → relay | 3 versions, 4 client |
| `challenge` | relay → member | 3 version, 4 relay id, 5 nonce, 6 limits |
| `auth` | member → relay | 3 signing key, 4 agreement key, 5 signature |
| `welcome` | relay → member | 3 member id, 4 relay epoch, 5 spaces |
| `push` | member → relay | 2 req, 3 space, 4 frames |
| `pushed` | relay → member | 2 req, 3 results |
| `pull` | member → relay | 2 req, 3 space, 4 epoch, 5 after, 6 limit |
| `entries` | relay → member | 2 req, 3 space, 4 entries, 5 head |
| `subscribe` | member → relay | 2 req, 3 space, 4 epoch, 5 after |
| `unsubscribe` | member → relay | 2 req, 3 space |
| `added` | relay → member | 3 space |
| `keys` | member → relay | 2 req, 3 space, 4 epoch, 5 after |
| `keys` | relay → member | 2 req, 3 space, 4 envelopes, 5 chain, 6 controls, 7 next |
| `person-keys` | member → relay | 2 req, 3 space, 4 after (absent for the first page) |
| `person-keys` | relay → member | 2 req, 3 space, 4 records, 5 next (absent on the last page) |
| `put-person-keys` | member → relay | 2 req, 3 space, 4 records |
| `ok` | relay → member | 2 req |
| `upload` | member → relay | 2 req, 3 space, 4 size |
| `upload` | relay → member | 2 req, 3 id, 4 url |
| `file-upload` | member → relay | 2 req, 3 space, 4 id, 5 size, 6 hashes |
| `file-upload` | relay → member | 2 req, 3 parts, 4 stored |
| `file-commit` | member → relay | 2 req, 3 space, 4 id |
| `file-commit` | relay → member | 2 req |
| `file-fetch` | member → relay | 2 req, 3 space, 4 id |
| `file-fetch` | relay → member | 2 req, 3 url, 4 size |
| `file-copy` | member → relay | 2 req, 3 from, 4 to, 5 id |
| `file-copy` | relay → member | 2 req |
| `put-backup` | member → relay | 2 req, 3 backup |
| `delete-backup` | member → relay | 2 req, 3 space |
| `backups` | member → relay | 2 req, 3 certificate, 4 after |
| `backups` | relay → member | 2 req, 3 backups, 4 next |
| `admit` | member → relay | 2 req, 3 admission |
| `ping` | member → relay | 2 req |
| `pong` | relay → member | 2 req |
| `error` | relay → member | 2 req, 3 code, 4 retry after, 5 removal |

| Map | Keys | Where |
| --- | --- | --- |
| `limits` | 1 largest message, 2 changes per push, 3 largest frame | `challenge`, key 6 |
| `upload reference` | 1 upload id | An element of `push`'s frames, in place of a frame's bytes |
| `result` | 1 accepted position, 2 duplicate position, 3 rejected code | An element of `pushed`'s results; it holds exactly one of the three keys |
| `entry` | 1 position, 2 accepted at, 3 frame or download | An element of `entries`' entries, and of `keys`' envelopes, chain and controls; `error`'s removal, always with its frame |
| `download` | 1 url, 2 size | An entry's key 3, in place of a frame's bytes |
| `record` | 1 person-key id, 2 generation, 3 writer member id, 4 wrapped, 5 signature | An element of `person-keys`' and `put-person-keys`' records |
| `part` | 1 n, 2 url | An element of `file-upload`'s parts |

The requests of the pairing mailbox ([The pairing mailbox](#the-pairing-mailbox)) take their keys by the same rule, as RFC 0019 gives them:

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

So a push of two frames, the second through an upload, is `{1: "push", 2: 7, 3: space id, 4: [frame bytes, {1: upload id}]}`, and its answer `{1: "pushed", 2: 7, 3: [{1: 41}, {3: "bad_signature"}]}`.

### Opening a connection

```text
member → relay   hello      {versions: [1], client: "ncdb-rs/0.3"}
relay  → member  challenge  {version: 1, relay id, nonce: 32 random bytes, limits}
member → relay   auth       {signing key, agreement key, signature}
relay  → member  welcome    {member id, relay epoch, spaces: [space ids this member belongs to]}
```

- `hello` lists the protocol versions the member speaks. The relay picks the highest it also speaks, or answers `unsupported_version` and closes.
- `hello` may carry a client string, such as `ncdb-rs/0.3`, to help debug version problems. It is optional, and the relay sees it (see [What the relay sees](#what-the-relay-sees)).
- `challenge` carries the relay id (a stable random id of this relay deployment), a fresh nonce and the limits above.
- `auth` carries the member's two public keys and an Ed25519 signature, with its member signing key, over `H("nocentraldb/relay-auth" || relay id || nonce)`. This is RFC 0003's relay authentication ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)): the context string keeps this signature from ever being mistaken for the signature of a change, and binding the relay id keeps one relay from replaying a member's answer against another. A separate authentication key is the alternative RFC 0003 names there.
- The relay computes the member id from the two public keys, as RFC 0003 defines it, and verifies the signature. From then on the connection acts as that member id, and only as it.
- `welcome` lists the spaces the member belongs to when it connects, and the member pulls and subscribes to each. A space the member is added to while it is connected reaches it through `added` (see [Subscribe](#subscribe-follow-a-space-live)).
- `welcome` carries the relay epoch. A member that stored positions under another epoch of this relay treats them all as unconfirmed (see [Restores and the relay epoch](#restores-and-the-relay-epoch)).

A connection proves possession of a member key, nothing more. Whether that member may read or write a space is checked per request, against the space's membership, every time.

The relay accepts a connection from any `Origin`. A browser sends one with every WebSocket, and any app's website may reach a relay: the signature above decides which member a connection acts as, and the membership decides what it may do. A list of allowed origins on the relay was not taken: it adds setup and decides nothing the signature does not.

![Opening a connection: the member sends hello with its versions and client string; the relay answers challenge with its version, relay id, a nonce and the limits; the member signs the relay id and the nonce with its member signing key and sends auth with its two public keys and the signature; the relay computes the member id, verifies the signature and answers welcome with the member id, the relay epoch and the member's spaces; the member pulls and then subscribes to each space; later, when an admin's membership entry adds the member to a space, the relay sends added and the member pulls and subscribes to that space](0007-opening-a-connection.svg)

The member key is the only authentication the protocol requires, and the only one our AWS backend uses: no new party learns who the members are, no token can be stolen and replayed, and the SDK already holds the key. Bearer tokens from an identity service, such as Cognito or OAuth, were not taken: they add a party that knows every member's identity and can mint access. A relay backend is an adapter, and a developer who builds their own adapter on top of ours can put an authentication step of their own in front of the connection, for example Cognito or their company's single sign-on. That step decides who may open a connection at all; the challenge above still decides which member the connection acts as, and the membership checks still decide what it may do. Such a step adds a party that learns who connects, which the developer then names in their own list of what their server sees.

### Admit: present an admission token

```text
member → relay   admit  {req, admission}
relay  → member  ok     {req}
```

- `admit` carries an admission token, the canonical CBOR map that an app's backend signed with its admission key ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)), as bytes. The SDK reads the token's text form, `ncdb-admit-1:`, or `ncdb-admit-2:` for an admission with a file limit ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)), and sends the map; it refuses a text that is not one before anything reaches the relay (pm, 2026-11-23, NOC-469).
- A member sends it after `auth`, as any request. The relay answers `malformed` when the bytes are not an admission's canonical map, and `not_allowed` when the admission names another relay id, verifies under none of the admission keys the operator configured (`NCDB_ADMISSION_KEYS` on AWS, `--admission-key` on a self-hosted `ncdb-relay`; 2026-11-27, NOC-516), or has lapsed by the relay's clock: it holds while the clock, in milliseconds, is below its until × 1000 (pm, 2026-11-23, NOC-469).
- Otherwise the relay records, under the admission's identity, its until, its spaces, in version 2 its file bytes, and the admission key that signed it, and answers `ok`. A later admission for the same identity replaces its until, its spaces and its key; it replaces the file bytes only when it is of version 2, and one of version 1 leaves them as they are, so an app raises or lowers the file limit with an admission of version 2 (Carsten, 2026-12-19, NOC-1002). It keeps the count of spaces the identity created under its admissions, so an app renews an admission or raises its spaces by issuing a new one, and renewing grants no new spaces (2026-11-23, NOC-493).
- The admission gates only the creation of spaces ([What the relay checks](#what-the-relay-checks), "Who may create a space"). Its identity's spaces keep working when it lapses.

**What it does not do.** An admission carries no time of issue, so the relay cannot tell an older admission from a newer one: a member that kept an older admission that has not lapsed can present it again and get back that admission's spaces, file bytes and until, even when the app's newest one grants fewer or lapses sooner. The app bounds this by the until it chooses (2026-11-23, NOC-493). An admission does not prove that its presenter holds the identity; it admits only geneses whose certificate names that identity ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)).

### Push: append signed, encrypted changes

```text
member → relay   push    {req, space, frames: [frame | {upload: id}, ...]}
relay  → member  pushed  {req, results: [result, ...]}

result = {accepted: position}
       | {duplicate: position}     the relay already holds this change id
       | {rejected: error code}
```

The relay checks each frame (see [What the relay checks](#what-the-relay-checks)) and appends the accepted ones in the order of the array, at the next free positions. One result per frame, in the same order. The frames of one push are checked one by one: a rejected frame does not stop the frames after it, because the changes are independent and convergence never depends on the relay's order.

A **duplicate** is not an error. A member that pushes a change the relay already holds, for example one it received directly from another member in island mode, learns the change's position and records it.

A push is **idempotent**: if the connection drops before `pushed` arrives, the member pushes the same frames again and gets `duplicate` for the ones that made it.

### Pull: read from a cursor

```text
member → relay   pull     {req, space, epoch, after: position, limit}
relay  → member  entries  {req, space, entries: [entry, ...], head}

entry = {position, accepted at, frame | {download: url, size}}
```

The relay answers with the entries after the cursor, in position order, up to `limit` and up to the message size. Positions are dense, so the member sees at once whether the page is complete: the last entry's position is the next cursor, and the member pulls again until it reaches `head`. `accepted at` is the relay's clock when it appended the change; RFC 0002 uses it only as a diagnostic.

A cursor is valid only in the epoch it was taken in. A `pull`, `subscribe` or `keys` that names another epoch gets `epoch_changed`, never entries. A member that has never pulled a space starts at cursor 0. A member that joins a space pulls the whole log, as RFC 0003 requires, so that it can walk the key chain and decrypt the full history. Before that first pull, it reads the space's control changes through `keys` ([Keys and the person-key store](#keys-and-the-person-key-store)), so that it can open each change of the pull as its page arrives, instead of only once the pull reaches its own key envelope at the head of the log (2026-11-29, NOC-637).

### Subscribe: follow a space live

```text
member → relay   subscribe    {req, space, epoch, after: position}
relay  → member  entries      {req, space, entries, head}        catch-up pages, as for a pull
relay  → member  entries      {space, entries, head}             later, whenever changes are appended
relay  → member  added        {space}                            when a control change makes this member current in a space
member → relay   unsubscribe  {req, space}
```

A subscription first catches the member up from its cursor, like a pull, and then sends every newly appended entry as it is appended. Live entries carry the frame when it fits in one message and a download link otherwise. Each live message carries the space's head, so a member that missed a message, for example because the relay dropped it, sees the gap and pulls the missing range. Nothing polls (use case 7).

A subscription lives as long as its connection. When the relay appends a membership entry that removes a member, it ends that member's subscriptions to the space with `removed_member`, which carries the control change that removes it and nothing else of the space (see [The errors](#the-errors)). The member folds it like any member, so its own changes above the cutoff become rejected on its own copy too, and the SDK tells the app which of its writes no member accepts ([RFC 0008, "A member removed while offline who keeps writing"](0008-membership.md#a-member-removed-while-offline-who-keeps-writing); 2026-11-20, NOC-383). Serving a removed member nothing was not taken: its copy would keep those changes folded, unlike every other copy, and the app could not show the person what was lost.

**A member added while it is connected.** When the relay accepts a control change that makes a member current in a space, such as a membership entry that adds it, it sends `added {space}` to each of that member's open connections. The member then pulls the space and subscribes to it, as it does for a space named in `welcome`; a member that already follows the space has nothing to do. Delivery is best-effort, like live entries: a lost `added` is recovered at the next reconnect, when `welcome` names the space. An invitation then takes effect at once in a live app, for one new message and one index on `connections`; the relay already resolves the membership on each control change, so it knows who was added. A `spaces` request that the SDK sends on a timer, such as every 5 minutes, was not taken: a delay of up to the timer, and every idle member pays the requests. Nor was leaving it to the next reconnect, within 2 hours, unless the app forces one.

### Keys and the person-key store

Key envelopes, key chain entries, the genesis, membership entries and every other control change arrive with the log. Two requests let a member read them, and its keys, without reading the whole log first, and keep the person-key store that RFC 0003 puts on the relay:

```text
member → relay   keys              {req, space, epoch, after: position}
relay  → member  keys              {req, space, envelopes: [entry], chain: [entry], controls: [entry], next}
                                   envelopes: the key envelopes addressed to this member id
                                   chain:     the key chain entries
                                   controls:  every other control change
                                   next:      the position to ask again after; absent when the answer is complete

member → relay   person-keys       {req, space, after}
relay  → member  person-keys       {req, space, records: [record, ...], next}
                                   after: the person-key id the page starts after; absent for the first page
                                   next:  the person-key id to ask again after; absent when the answer is complete
member → relay   put-person-keys   {req, space, records: [record, ...]}
relay  → member  ok                {req}

record = {person-key id, generation, writer member id, wrapped, signature}
```

**What `keys` returns.** Every control change of the space after `after`, in position order, whatever its verdict, sorted into three lists: the key envelopes addressed to the member that asks, every key chain entry, and every other control change: the genesis, membership entries, key envelopes to other members, person-key entries, shred entries, account key statement entries, erasure decisions and entry types the relay does not read. An equivocated genesis comes with the genesis, so that the member picks the same one every member picks ([RFC 0008, "How the relay and members recognise it"](0008-membership.md#how-the-relay-and-members-recognise-it)). Each is an entry as a pull gives it, with its position, its time of acceptance and its frame, or a download for a frame that does not fit into the message. A member sends `keys` with `after` 0 before its first pull of a space it holds no space key for: a space that `welcome` or `added` names and that it is joining. The answer holds what the member needs to open its envelope and the changes after it: the envelope's author is known only from the genesis or a membership entry that adds it, that entry is valid only when its own author held the right to write it, back to the genesis ([RFC 0008, "Folding the membership state"](0008-membership.md#folding-the-membership-state)), and the authors of sealed changes are known from the same entries. Each of those entries is judged in its causal past, which holds every control change its author had seen, of any type ([RFC 0008, "The function"](0008-membership.md#the-function)): a member that lacked one, such as an envelope to another member, would judge the entry with a gap, and its own add could give it no role until the pull brought the missing change. The envelopes and the chain alone would open a space only where the creator wrote every envelope and every change.

**Every control change, not a chosen few.** The relay returns every control change of the space, not the ones it judges the member needs: which entries make an envelope's author a member, and which causal pasts they rest on, is what the member's fold decides, and a relay that chose them would decide part of a check the member must run itself. It tells the member nothing a pull does not: every current member pulls every control change, and an envelope to another member stays sealed to that member's key; person-key records still come only through `person-keys`. A space's control changes are few beside its sealed changes: one add and one envelope per member and generation, one person-key entry per person and record, and each removal, rotation, shred and statement.

**Pages.** An answer is one message, at most 23 KiB, like every message ([Transport and encoding](#transport-and-encoding)). The relay reads the log after `after` and stops when the next entry would not fit, or when it has read as much of the log as one answer may read, a bound each backend sets so that one answer stays within its time limits. `next` is then the last position it read, and the member asks again with `after` set to it, until an answer comes without `next`. An answer may hold no entry at all, when the relay read up to its bound without meeting a control change. `epoch` is the relay epoch the member's positions belong to, as for a pull: when the epoch changed between two answers, the relay answers `epoch_changed`, and the member starts again at 0 under the new epoch.

**How the member checks it.** It takes every entry of the answer through RFC 0002's steps, as it takes the same changes from a pull: the frame decodes and is canonical, its signature verifies, the genesis derives the space id, and each membership entry is valid in its causal past ([RFC 0008, "Folding the membership state"](0008-membership.md#folding-the-membership-state)). It opens its envelope only if the envelope passes those checks, and walks the key chain from there. None of this rests on the relay: every entry is a signed control change that the member would accept or reject the same way from a pull, so a relay that alters one gets it rejected. A relay that leaves an entry out, or holds back the last page, only delays what the pull then brings: the pull reads the whole log in dense positions, so the member sees any entry the relay left out of `keys` when the pull reaches it. A relay that leaves out a removal can make the member fold the removed member's later changes for that while; they are un-folded when the pull brings the removal, as for any member that is behind ([RFC 0006, "Control changes and changes that wait for them"](0006-local-view.md#control-changes-and-changes-that-wait-for-them)). The relay can withhold changes or show members different subsets of a log in any case (GENESIS.md); `keys` gives it no other power.

**What the member does with it.** It appends the entries to its log with their relay positions and folds them, one transaction per answer, as a page of a pull ([RFC 0006, "A space being joined"](0006-local-view.md#a-space-being-joined)). Its cursor does not move: the pull still starts at 0, and brings the same changes again, which the member recognises by their ids (RFC 0002). Then every page of the pull folds as it arrives. A member that gets an answer without key 6 is talking to an older relay, whose answer holds only the envelopes and the chain: it folds what came and pulls from 0, and the space opens only when the pull reaches its envelope.

**What it does not return.** The sealed changes, which come with the pull alone, and the person-key records, which come through `person-keys`.

**Pages of person-key records.** A `person-keys` answer is one message, at most 23 KiB, like every message ([Transport and encoding](#transport-and-encoding)), and so is a `put-person-keys` request. The relay serves the space's records in person-key id order, from the first or after `after`, and stops when the next record would not fit. `next` is then the id of the last record it read, and the member asks again with `after` set to it, until an answer comes without `next`. A space whose records fit into one message gets one answer without `next`, as it did before pages; a space of a few thousand persons takes a few dozen answers. The cursor is a person-key id, not a position: records are not entries of the log, and a record that is replaced or deleted between two answers moves no other record's place in the order. A record put between two answers comes in a later answer when its id sorts after the cursor, and otherwise with the member's next fetch; the member checks each record against its commitment either way. A member that holds more records to put than fit into one message puts them in several requests, each answered on its own. An answer that held every record of a large space was not taken: it does not fit into one message, so the relay could only answer `too_large`, and every member of the space failed to fetch any person key.

**An older member or relay.** A member written before pages sends no `after`, gets the first page and does not read `next`: it holds the person keys of that page, and the personal fields of the persons on later pages stay closed to it until it is updated, as on a device that has not fetched their keys yet. Nothing is lost, since the records stay on the relay. A newer member sends `after` only after an answer that carried `next`, which an older relay never sends: an older relay refuses a request with a field it does not know as `malformed`, and it answers the first request with every record, as before.

The store follows [RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key). The relay cannot see inside a wrapped person key, so it relies on what sits outside the wrapping and on the log:

- **The log names every person key.** A member that creates or re-wraps a person-key record appends a **person-key entry**, a control change. It holds the person-key id, the commitment to the key (RFC 0003), the generation the record is wrapped under and the SHA-256 hash of the record. [RFC 0008](0008-membership.md#person-key-entry) defines the entry.
- **Every record is signed.** A record carries the person-key id, the generation it is wrapped under and the member id of its writer in the clear. The writer signs it with its member key, with the context string `"nocentraldb/person-key-record"`.
- **The relay accepts a record only under four conditions.** Its uploader is a current member. Its signature verifies against the writer's key, even if the writer has since left the space. Its person-key id is named by a person-key entry in the log whose generation and record hash match it, and destroyed by no shred entry. Its generation is the stored record's generation or descends from it in the generation graph ([RFC 0008](0008-membership.md#how-the-relay-applies-the-rules)). Otherwise the relay answers `bad_record`. The check and the write are one step: the backend stores the records only if the stored records are still the ones they were checked against, so two members that put a record of one person key at the same time cannot both replace the generation each of them checked against ([The backend interface](#the-backend-interface)).
- **Members check the commitment.** A member accepts a record only if the signature verifies and the unwrapped key matches the commitment in the log. A relay that swaps records is caught, and the signature names who wrote each record.
- **A writer who has since left.** The relay accepts a record whose writer's signature verifies even if that writer has since left; the uploader must still be a current member, and members still check the commitment after unwrapping. A re-wrap written before a removal stays valid this way, and a removal does not strand a key.
- **Nothing deletes a record except a shred entry.** There is no delete request. The relay deletes a record only after it appended a verified shred entry for its person-key id. The entry must be signed by a current member and signed off by the account key of a second account (RFC 0003, narrowed by RFC 0008). The relay deletes the record as soon as it accepts the shred entry, by the same rule as on a member: no later change can reject an accepted shred ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)). A provisional shred, which a space with one account signs off itself, deletes its record only once the relay accepts the erasure decision that finalizes it, no sooner than 7 days after the shred ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)).
- **An erased person's record goes to no one.** `person-keys` leaves out the record of a person key that an accepted shred erases and no accepted take-back restored, for every member, one added or added back during a provisional erasure included: once a person's key is shredded, nobody may recognize that person again. The relay keeps the record of a provisional shred, serves it again after a take-back, and deletes it on a finalize.

**What this does not prevent.** A member of the space can still upload a record whose wrapped key does not match the commitment. Every member then rejects that record and reports its writer, and any member that still holds the key writes a correct one. Until then, new members cannot open that person's fields. A member could equally have leaked the person key itself (RFC 0003). Unsigned person-key records that any member may overwrite or delete were not taken: one member could erase a person's data without the second account's sign-off, or swap a key unnoticed ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).

### Space-key backups

An account may keep, for a space the app opted in, a backup of the space's keys sealed under a key derived from its recovery code ([RFC 0010, "Backing up a space's keys"](0010-accounts.md#backing-up-a-spaces-keys)). The relay keeps one backup per space and identity, and three requests reach it:

```text
member → relay   put-backup     {req, backup}
relay  → member  ok             {req}
member → relay   delete-backup  {req, space}
relay  → member  ok             {req}

member → relay   backups        {req, certificate, after}
relay  → member  backups        {req, backups: [backup, ...], next}
```

`backup` is the space-key backup's canonical map as bytes, as RFC 0010 gives it. The relay reads every field but the sealed keys, which it cannot open.

**Writing one.** The relay accepts `put-backup` only from a current member of the backup's space whose certificate names the backup's identity, and only if the backup's generations are the stored backup's or descend from them, the same rule as for person-key records ([Keys and the person-key store](#keys-and-the-person-key-store)). A backup that fails a check gets `bad_record`, as a person-key record does.

**Deleting one.** `delete-backup` comes from the same members, and deletes the space's backup for the identity their certificate names. The relay also deletes a backup once no member whose certificate names its identity is current in the space.

**Reading them.** `backups` carries a device certificate. The relay checks it as it checks a device that follows a pairing mailbox ([The pairing mailbox](#the-pairing-mailbox)): the certificate's member id is the connection's; its kind is a device; the statement verifies under the identity it names and the certificate under the account key the statement names; and the statement's number is no lower than the highest the relay has seen for that identity. A certificate that does not pass gets `not_allowed`. Otherwise the relay answers with the identity's backups, and `after` and `next` page through them. A lost device is shut out once the relay has seen the next account key statement.

**Reading a space without being a member.** Once `backups` has passed, the relay serves the connection `pull`, `keys`, `person-keys` and `subscribe` for each space whose backup it was given, never `push`.

Sealed backups that anybody may read who knows the identity were not taken: every member of a space the account shares knows its identity, and could collect the backups.

### The pairing mailbox

An account has a **pairing mailbox** at the relay, keyed by its identity, through which a new device pairs with at most one scan and without text copied between devices ([RFC 0019, "A pairing mailbox per account"](0019-pairing-through-the-relay.md#r1-a-pairing-mailbox-per-account)). Without a scan, the new device posts a request sealed to the account's mailbox key, and a device of the account that follows the mailbox challenges it with two positions of its fingerprint words and answers it. With one scan, the new device waits, and the device that scanned its invitation sends the answer. The relay opens neither: a request and an answer are sealed to keys it does not hold, and RFC 0019 gives their bytes. These flows show its messages:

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

member → relay       unfollow-mailbox  {req}
relay → member       ok                {req}
member → relay       pairing-status    {req, request id}
member → relay       withdraw-pairing  {req, request id}
relay → member       ok                {req}
```

- **`mailbox`** answers the account's mailbox record, the public record from which a new device derives the key it seals its request to. A certificate and a mailbox record travel as a byte string of their canonical map, as `admit` carries an admission: the relay checks and stores the exact signed bytes, and hands out the stored record byte for byte.
- **`follow-mailbox`** lasts as long as its connection, as a subscription does, or until `unfollow-mailbox`. The relay stores the record when it has none for the identity or the record's statement number is higher than the stored one's. One connection follows one mailbox. The relay lists the connection among the followers before it answers `ok` and replays the open requests, so that it misses no request posted in between. A new request may therefore reach the follower before the follow's `ok`, and the same request may arrive twice, live and replayed. A client keys requests by their request id. A replay of a request carries the same sealed bytes. `unfollow-mailbox` is answered with `ok`, after which no `pairing-request` follows.
- **`request-pairing`** is refused with `unknown_mailbox` when the relay holds no record for the identity, since no device of the account could open the request. **`wait-pairing`** needs no record, since nothing is sealed to it, and is refused with `unknown_mailbox` only when the relay does not serve the account.
- **`challenge-pairing`** comes from a connection that follows the mailbox, for an open request, and carries the positions as an array of two unsigned integers, different, from 1 to 32, counted from 1, in increasing order; others are `malformed` ([RFC 0019, "The challenge"](0019-pairing-through-the-relay.md#the-challenge)). The first one takes the request for its member: the relay stores the positions and that member with the request, answers `ok`, sends `pairing-challenge` to each open connection of the poster and `pairing-closed` with `"challenged"` to the other connections that follow the mailbox. A request that already has positions refuses another `challenge-pairing` with `not_allowed`, its own member's included, and one that lapsed, was withdrawn or replaced, was answered or was declined gets `unknown_request`, as a late `answer-pairing` does. Following the mailbox again replays a challenged request only to connections of the member that challenged it.
- **`answer-pairing`** and **`send-pairing`** come from a connection that follows the mailbox, or are refused with `not_allowed`. An `answer-pairing` that carries an answer for a request no device challenged, or that answers or declines a challenged request from another member than the one that challenged it, is refused with `not_allowed` too. A decline of a request no device challenged is taken. `answer-pairing` without sealed bytes declines the request. `send-pairing` closes the open wait of that member for that account, and gets `unknown_request` when there is none. The first answer or decline closes a request; a later one gets `unknown_request`.
- **`pairing-status`** lets a new device that reconnected ask what became of its request or wait: the relay answers `pairing-posted` while it is open, with the positions once it was challenged, `pairing-answer` once it was answered or declined, and `unknown_request` once it lapsed, was withdrawn or was replaced, or when the connection's member did not post it. **`withdraw-pairing`** is answered with `ok`, or `unknown_request`.
- **`pairing-closed`** gives the reason as text: `"answered"`, `"declined"`, `"withdrawn"`, `"replaced"`, `"lapsed"` or `"challenged"`, the last one to the devices that did not challenge it. A wait is never shown to the account's devices, so it closes without one.
- **Delivery is best-effort,** as for live entries. A device that missed a request gets every open one again when it follows the mailbox again, and a new device asks with `pairing-status`.
- **Ids and times.** A request id is 16 random bytes, and one of another length is `malformed`. `posted at` and `until` are milliseconds since the Unix epoch, by the relay's clock.

**Who follows, who answers, who posts.** To follow a mailbox, a device shows the relay its member certificate with the account key statement it carries, and the mailbox record. The relay checks, from public data only: the certificate's member id is the connection's; its kind is a device; the statement verifies under the identity it names and the certificate under the account key the statement names; the statement's number is no lower than the highest the relay has seen for that identity, which it already keeps for admission ([What the relay checks](#what-the-relay-checks)); and the record's statement is the certificate's and its signature verifies. A certificate that does not pass gets `not_allowed`, and bytes that are not a certificate's or a record's canonical map `malformed`. A lost device is therefore shut out once the relay has seen the next account key statement. Only a connection that follows the account's mailbox may challenge a request, answer a request or send an answer to a member that waits for that account. Any connection the relay has authenticated may post a request or wait, since a new device is a member of nothing yet.

**Which accounts have a mailbox.** The relay keeps a mailbox record, and takes requests and waits, only for an account it already serves: one on its allowlist, one whose admission holds, or one with a member in a space the relay holds ([RFC 0015, "How the relay takes it"](0015-relay-admission.md#how-the-relay-takes-it)). It knows the last from the account key statement number it recorded for the identity, from every genesis, add and statement entry it accepted, so it scans no space. An admission serves while its until has not passed, whatever its count of spaces, since a pairing creates no space. A relay does not become a message store for accounts that have nothing on it.

**The limits.**

- **One open request or wait per member.** A member that posts a request or waits while it has a request or a wait open anywhere on the relay replaces it: the relay closes the open one and takes the new one. For a replaced request it sends `pairing-closed` with `"replaced"` to the connections that follow its mailbox; a replaced wait was never shown to them, so it closes unseen.
- **Eight open requests and waits per mailbox.** A ninth gets `rate_limited`, with the time until the oldest one lapses as its retry after, in whole seconds rounded up, and a request or wait that would replace one keeps it open. A replaced request or wait frees its place before the new one counts.
- **Fixed sizes.** A request is 317 sealed bytes and an answer 398; the relay refuses any other length with `malformed`.
- **The relay's own rate limits** on connections and messages apply, as for every request ([The errors](#the-errors)).

**How long a request lives.** A request or a wait lives **10 minutes** from when the relay accepted it, by the relay's clock. Until then the new device may withdraw it, and a device of the account may answer it once, or decline a request. An answer is kept until the 10 minutes are over, so a new device whose connection dropped gets it when it asks again. The relay then deletes the request or wait and its answer. A withdrawal deletes it at once. A decline deletes the sealed request at once and keeps its id, its poster and its until until it lapses, so that `pairing-status` tells a device that reconnected that it was declined, not that it lapsed. A new device whose request or wait lapsed without an answer may post or wait again. The self-hosted relay sweeps lapsed requests and waits every second and tells the followers `pairing-closed` with `"lapsed"`. The AWS relay runs no timer between invocations: it sweeps the lapsed requests and waits of one mailbox when it reads that mailbox, and tells that mailbox's followers then. It reads the mailbox when a device follows it, after it answers `ok` and before it sends the open requests; before a request or a wait is posted to it; and after it answers a `ping` from a connection that follows it. A follower whose connection is idle pings within 5 minutes ([Liveness](#liveness)), so it hears `"lapsed"` within 5 minutes of the until, with no other call. Delivery is best-effort: a follower is not promised to hear `"lapsed"`.

### Large changes

A change whose frame does not fit into one message, such as a large paste into a rich-text field, travels through object storage:

```text
member → relay   upload    {req, space, size}
relay  → member  upload    {req, id, url}               a one-time upload URL, valid for 15 minutes
member → (url)   PUT the frame bytes
member → relay   push      {req, space, frames: [{upload: id}]}
```

The relay reads the uploaded bytes and checks them like any other frame. On a pull, a large entry carries a short-lived download URL instead of the frame. The largest frame the relay accepts is a protocol limit too: 16 MiB, large enough for rich-text pastes with images inlined, small enough that one change cannot block a member's pull. A change at the 16 MiB limit fits in 256 MiB of core memory, natively and in a browser tab's WebAssembly memory. A file is no change: it travels apart from the log ([Stored files](#stored-files)). 4 MiB was not taken, nor no limit with multipart uploads. The SDK never writes a change above the limit: it splits a larger write, between objects only, into several changes, and refuses one operation or one object that alone would exceed it with `tooLarge` before anything is written. A split write is not atomic on other members: the parts reach them one by one, and the relay may refuse one part while the others stand ([RFC 0009, "One write, one change"](0009-sdk-api.md#one-write-one-change); 2026-11-23, NOC-431).

The upload and download URLs answer CORS for any origin, the browser's preflight of the `PUT` included, so an app in a browser reaches them with `fetch()`. A URL is a one-time capability, valid for minutes, and carries no cookie, so an origin gains nothing by it that the URL's holder did not already have. Refusing large changes in the browser was not taken: a large paste would then sync from every device but a browser.

### Stored files

A stored file, an original of up to 1 GiB, sits in the space's **file store**, beside the log, not in it ([RFC 0022, "At the relay"](0022-files-and-images.md#at-the-relay)). It is no change: it has no position, no author sequence and no place in any member's fold, and only its reference, inside a change, says which object holds it. The member seals it before it leaves the device, under a key the relay never holds, and sends it in parts of 8 MiB; the file id is a hash over the parts' SHA-256 hashes ([RFC 0003, "Sealed file"](0003-keys-and-cryptography.md#sealed-file)). Four requests carry it, each a message of its own on the member's connection:

```text
member → relay   file-upload   {req, space, id, size, hashes}
relay  → member  file-upload   {req, parts: [{n, url}]}  or  {req, stored: true}
member → (url)   PUT each part
member → relay   file-commit   {req, space, id}
relay  → member  file-commit   {req}
member → relay   file-fetch    {req, space, id}
relay  → member  file-fetch    {req, url, size}
member → relay   file-copy     {req, from, to, id}
relay  → member  file-copy     {req}
```

- **`file-upload`** needs a writer of the space, by the membership table, as a push does. Its `hashes` are each part's SHA-256 hash, 32 bytes, part 0 first; hashes that do not hash to the id, or whose number is not the size's number of parts, are refused with `file_mismatch` before anything begins. The first call begins an upload in parts and records its member; the relay answers a presigned URL for parts it does not hold yet, valid for 15 minutes, each fixing the part's size and its SHA-256 checksum, the hash the member computed, so the store itself refuses other bytes. A part's `n` is its index from 0, as RFC 0022's format numbers parts; on AWS it is S3's part number n + 1. A later call by the same member, after a dropped connection or once the URLs expired, answers only parts still missing: the upload resumes. An answer carries as many part URLs as fit into one message, at most 23 KiB before base64 ([Transport and encoding](#transport-and-encoding)); the member uploads those parts and calls `file-upload` again for the rest, as it does to resume. A presigned URL runs to more than a kilobyte, so a file's 129 parts never fit into one answer. A call by another member for an upload already begun is refused with `not_allowed`. An upload that has received no part for 10 minutes is taken over by another writer whose hashes give the same id, so another holder can finish it: it begins anew for that member, and the parts the earlier member puts later fail. The relay answers `stored: true` when the space's store holds the file already.
- **`file-commit`** reads the checksums the store keeps for the parts, computes the file id from them, compares it and the size with the request, finishes the upload, and records the file: its id, size, uploader and time. A file is in the store only once committed. Committing again is no error. An upload never committed is dropped after 7 days.
- **`file-fetch`** needs a current member of the space, any role. It answers a presigned GET URL valid for 5 minutes. The member checks every chunk as it reads, and resumes a broken download with a range request from the first chunk that did not verify, asking for a new URL when the old one has expired.
- **`file-copy`** needs a current member of the space `from` and a writer of the space `to`. The relay copies a committed file of `from`'s store into `to`'s store under the same id, without the member sending a byte, and counts it against `to`'s quota ([RFC 0016, "Its files"](0016-moving-an-object.md#its-files)).
- **The largest sealed file** the relay accepts is the sealed size of a file of 1 GiB, 1,073,741,824 bytes, padded: 129 parts at most.
- **The quota.** A commit or a copy that would take the stored bytes of the spaces an identity created above its limit, `fileBytes`, is refused with `file_quota`. The limit comes from the identity's admission, or else the operator's configuration; with neither there is none ([RFC 0015, "Stored file bytes"](0015-relay-admission.md#stored-file-bytes)).

The relay never reads a file's bytes: the store checks each part's checksum as it arrives, and `file-commit` reads the checksums back. The URLs answer CORS for any origin, as the URLs of large changes do, so a browser uploads and fetches with `fetch()`. A file in the log, as a run of changes of up to 16 MiB each, was not taken: it could never be deleted, and every member that joins would download every file before it could read the space.

### Liveness

The member sends `ping {req}` when its connection has been idle for 5 minutes, and the relay answers `pong {req}`. Every request has a bound: when its answer has not arrived 30 s after the member began to send it, the connection counts as lost. This holds for `push`, `pull`, `subscribe`, `keys` and `ping` alike, and also when the send itself has not completed by then, as on a connection whose packets are dropped and which nobody closes. The member then closes the socket, reports the connection as offline, and reconnects. There is no state between connected and offline. A relay may close any connection at any time (API Gateway closes every connection after 2 hours); the member reconnects, authenticates again and resubscribes from its cursors. Reconnects back off with jitter, so 1,000 agents do not reconnect in the same second after an outage ([Island mode](#island-mode)).

### The errors

Every error is a CBOR map `{1: "error", 2: req, 3: code, 4: retry after (seconds, optional), 5: removal (optional)}`, or a `rejected` result inside `pushed`. An error names the code, and for a rejected frame its position in the push. It carries a frame in one case only: when the relay answers a pull or a subscription with `not_member` or `removed_member`, and the member asking was a member whom an accepted control change removed, key 5 holds that change's entry, `{1: position, 2: accepted at, 3: frame}`. It is the member's latest accepted removal, as `resolve` of the space's control changes gives it. The relay reveals nothing else of the space to a former member, and a member id the space never held gets the error alone. A removal is a small control change; one whose frame would not fit into the message is left out, and the error goes without it. A pull and a subscription carry the removal each time they are refused, so a member removed while offline receives it on reconnect, when it pulls first (see [Island mode](#island-mode)), as one connected when it was removed receives it at the end of its subscription.

| Code | When | What the member does |
| --- | --- | --- |
| `unsupported_version` | The relay speaks none of the member's protocol versions. | Upgrade. Keep working in island mode. |
| `unauthenticated` | A request arrived before a valid `auth`, or the signature was wrong. | Reconnect and authenticate. |
| `not_member` | The connection's member id is not a current member of the space. | Fold the removal at key 5, if the error carries one, record its position and leave the cursor where it is; then stop syncing the space. The SDK reports it, and the member's own changes above the cutoff as rejected. A pushed change refused with `not_member` is pushed again once the relay names the space for this member, in `welcome` or `added`, or its epoch changes. |
| `removed_member` | The member was removed from the space while it followed it; sent once, with the removal at key 5, then the subscription ends. | As `not_member`: the member folds its removal and keeps its local copy (RFC 0003), unless the app opened the database with `discardWhenRemoved` ([RFC 0009, "Discarding a space's copy"](0009-sdk-api.md#discarding-a-spaces-copy)). |
| `unknown_space` | The relay holds no log for this space id. | Create the space, or check the id. A pushed change refused with `unknown_space` is pushed again once the relay names the space for this member, in `welcome` or `added`, or its epoch changes. |
| `space_exists` | A space-creating change names a space the relay already holds. | Choose a new space id. |
| `not_allowed` | The member may not create spaces on this relay (see [What the relay checks](#what-the-relay-checks)), or the relay does not take the admission of an `admit` (see [Admit](#admit-present-an-admission-token)), or the certificate of a `backups` does not pass ([Space-key backups](#space-key-backups)), or the certificate of a `follow-mailbox` does not pass, or a `challenge-pairing`, `answer-pairing` or `send-pairing` comes from a connection that does not follow the account's mailbox, or a `challenge-pairing` names a request that already has positions, or an `answer-pairing` carries an answer for a request no device challenged, or answers or declines a challenged request from another member than the one that challenged it ([The pairing mailbox](#the-pairing-mailbox)), or another member's `file-upload` names an upload already begun ([Stored files](#stored-files)). | The SDK reports it. |
| `malformed` | The frame is not well-formed or not canonical CBOR (RFC 0002), or the bytes of an `admit` are not an admission's canonical map, or the certificate or mailbox record of a `follow-mailbox` is not its canonical map, or a sealed pairing request is not 317 bytes, a sealed answer not 398, a request id not 16, or the positions of a `challenge-pairing` not two different integers from 1 to 32 in increasing order ([The pairing mailbox](#the-pairing-mailbox)). | Report it as a bug; never retry the same bytes. |
| `too_large` | The frame exceeds the largest frame the relay accepts. | The SDK reports it; the change stays local. The SDK's own writes never meet it, since it splits or refuses a write above the limit ([Large changes](#large-changes)); a change of another client may. |
| `unsupported_suite` | The relay does not know the change's suite and so cannot verify its signature. | Keep the change, and push it to this relay again on each new connection, so that it reaches the relay once it is upgraded. |
| `bad_signature` | The signature does not verify against the author's signing key. | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `author_not_member` | The author holds no grant that writes under the change's generation, or the change's author sequence lies above the cutoff of a revocation (RFC 0008). | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `membership_rule` | A control change breaks the membership rules (RFC 0008). | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `too_early` | An erasure decision that finalizes a provisional shred arrived less than 7 days, by the relay's clock, after the relay accepted that shred ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account); 2026-11-11, NOC-230). | Keep the change. It is not recorded as a refusal: it stays unconfirmed, and the member pushes it to this relay again an hour later, and on every new connection, until the relay accepts it. |
| `epoch_changed` | The cursor belongs to an earlier relay epoch, for example after a restore. | Treat every stored position of this relay as unconfirmed, pull from 0, push every change the relay lacks whose refusal does not stay (see [Restores and the relay epoch](#restores-and-the-relay-epoch)). |
| `bad_record` | A person-key record is unsigned or badly signed, has no person-key entry with its generation and record hash, names a person-key id a shred entry destroyed, or would replace a record whose generation it does not descend from; or a space-key backup fails the checks of [Space-key backups](#space-key-backups). | Report it as a bug; never retry the same record. |
| `compacted` | The cursor points before a range moved into the archive (the compaction RFC). | Fetch the archive, then pull from its end. |
| `bad_cursor` | The cursor is negative or above the head. | Pull from 0 or from the last confirmed position. |
| `rate_limited` | The member or the space exceeded its quota, or a request or wait would exceed the pairing mailbox's limits ([The pairing mailbox](#the-pairing-mailbox)). | Retry after the given time. |
| `unavailable` | The backend failed or timed out. | Retry with backoff. Nothing was appended. |
| `file_missing` | The space's store holds no committed file under that id ([Stored files](#stored-files)). | A member that holds the file uploads it again; another reads the file as `waiting`. |
| `file_too_large` | The file's size is above the largest sealed file the relay accepts. | The SDK reports it; its own `space.files.add` refuses such a file first. |
| `file_mismatch` | The parts do not match the id or the size. | Read the file as `damaged`, naming the member who wrote the file into the space. |
| `file_quota` | A commit or a copy would take the identity's stored file bytes above its limit. | A file the member keeps waits on its writer: report `fileQuota` in the space's status, and upload it again once the relay accepts it. In a browser, a file above the cache limit is refused at `space.files.add` instead, and nothing is kept ([RFC 0009, "Files"](0009-sdk-api.md#files)). |

The requests of the pairing mailbox add two codes ([The pairing mailbox](#the-pairing-mailbox)):

| Code | When | What the member does |
| --- | --- | --- |
| `unknown_mailbox` | The relay holds no mailbox record for the identity, so no device of the account could open a request, or it does not serve the account. | The SDK reports it; the app pairs with one scan or the two codes. |
| `unknown_request` | The request id names no open request or wait this connection may answer or ask about, or the member id no open wait for the account: it lapsed, was withdrawn, replaced or answered, or another member posted it. | The SDK reports a lapsed request or wait; the new device may post or wait again. |

A change the relay refuses is not dropped by the member. If the member already folded it, it stays folded. The member records the relay's refusal next to the change and checks the change again against its own control changes ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). `rate_limited` and `unavailable` are no refusals: the relay appended nothing, the change stays unconfirmed, and the member retries as their rows say. Whether the member pushes a refused change to that relay again depends on the code. A refusal with `unknown_space` or `not_member` says that the space, or this member in it, is missing at the relay, not that the change is bad: the member forgets the refusal, and pushes the change again, once the relay names the space for this member, in `welcome` or `added`, or its epoch changes ([Restores and the relay epoch](#restores-and-the-relay-epoch)). A `too_early` is not recorded as a refusal either: the change stays unconfirmed, and the member pushes it again an hour later, and on every new connection, until the relay accepts it. An `unsupported_suite` waits for an upgraded relay: the relay names no version of its own, so the member pushes the change again on each new connection, and the refusal shows until then. After any other refusal the member pushes the change again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). The SDK reports the refusal (principle 3). A `rejected` result for one change says nothing about the others in the same push.

## What the relay checks

The relay runs every check below in its core, the same on every backend, before the backend appends anything.

| Check | With which data | Why it needs no content key |
| --- | --- | --- |
| The connection holds the member key it claims. | The two public keys and the signature in `auth`, against the relay's nonce. | Signature verification uses only the public key. |
| The uploader may write to the space. | The membership table: the connection's member id is a current member. | Membership comes from membership entries, which are control changes: signed, not encrypted. |
| The frame is well-formed and canonical. | The frame bytes: decode, re-encode, compare (RFC 0002). | Structure, not content. The payload is a byte string the relay never opens. |
| The frame is not too large. | Its length. | |
| The relay knows the suite. | Header key 8, the suite id. | It is a number in the signed header. |
| The signature is valid. | The author's public signing key, from the membership table, and the signed header bytes (RFC 0003, Ed25519, strict verification). | Encrypt-then-sign: the signature covers the ciphertext, so it verifies without decrypting (RFC 0003). |
| A sealed change's author may write it. | The header's author, author sequence and generation, against the membership table: the author's grants with their from generations, the revocations with their cutoffs, and the generation graph ([RFC 0008](0008-membership.md#sealed-changes)). | Numbers in signed headers and control bodies; nothing is decrypted. |
| A control change obeys the membership rules. | `resolve` of [RFC 0008](0008-membership.md#how-the-relay-applies-the-rules) over the relay's log plus the change, the same code the members run; the control body, which RFC 0002 makes readable to the relay. | Control bodies carry ids, public keys, wrapped keys and shred ids, never content. A key envelope is HPKE ciphertext to one member; the relay stores it and cannot open it. |
| A person-key record is acceptable (RFC 0003, "The person key"). | The writer's signature over the record's clear fields and wrapped bytes; the person-key entries and shred entries in the log; the generation of the stored record. | Signature verification and ids only. The relay never unwraps the record; the commitment is checked by members. |
| A shred entry is signed by a current member and signed off by a second account, or provisionally by the performer's own account in a space with one account. | The member's signature, and the account key signature, against the member certificates in the membership table (RFC 0003, RFC 0008). | Signature verification uses only public keys. |
| An erasure decision that finalizes a provisional shred comes no sooner than 7 days after the relay accepted the shred; otherwise `too_early`. | The shred's change id in the decision, and the time the relay accepted the shred, which the `log` table already keeps as "accepted at" (2026-11-11, NOC-230). | A change id and a time of the relay's own. |
| A space-key backup is acceptable ([Space-key backups](#space-key-backups)). | The writer's certificate in the membership table, and the space's generation graph against the stored backup's generations. | Certificates, ids and the generation graph. The sealed keys stay sealed. |
| A connection may read an identity's backups. | The device certificate in `backups`, as for a pairing mailbox. | Signature verification uses only public keys. |
| A connection may follow an account's pairing mailbox ([The pairing mailbox](#the-pairing-mailbox)). | The device certificate and the mailbox record in `follow-mailbox`, and the highest statement number the relay has seen for the identity. | Signature verification uses only public keys. |
| A pairing challenge, answer or decline comes from a device of the account. | Whether the connection follows the account's mailbox. | A record of the relay's own. |
| A request is challenged once. Only an answer needs a challenge, and only the member that challenged a request answers it, or declines it once it is challenged. | The member and the positions the relay stored with the request. | A record of the relay's own. |
| The relay serves the account a request or wait is for. | Its allowlist, the identity's admission, and the statement number it recorded for the identity. | Identities and numbers. |
| A request or wait stays within the mailbox's limits. | The open requests and waits of the member and of the mailbox, and the length of the sealed bytes. | Counts and lengths. The sealed bytes stay sealed. |
| The change is not already in the log. | The change id, which the relay computes from the frame (RFC 0002). | A hash of the bytes. |
| The reader may read the space. | The membership table, on every pull, subscribe, keys and person-keys request; or, for a connection that is no member, the backups that its `backups` request was given. | As above. |
| A stored file's uploader may write to the space, its fetcher read it, and its copier read the one space and write the other. | The membership table, on every `file-upload`, `file-fetch` and `file-copy`. | As above. |
| A stored file's parts match its id and size. | The SHA-256 checksum the store keeps for each part, and the parts' sizes ([Stored files](#stored-files)). | The id is a hash over the parts' hashes of the sealed bytes; nothing is decrypted. |

**A change the log already holds.** The relay looks for the change id first. When the log holds it and the change's author is the uploader, the answer is `duplicate`, before the uploader and membership checks. A member whose own leave was appended, but whose answer was lost, then gets the position it pushed for, as "Push" promises: a push is idempotent (NOC-276). The author already holds the change, so it learns only the position its first push would have told it. When the uploader is not the author, the uploader must be a current member first, so a former member learns nothing about other members' changes, not even whether the relay holds them.

What the relay **does not** check, because it cannot without reading content, and what follows from that:

- **Whether a sealed payload decrypts**, or what it says. A member that writes garbage under a valid signature gets it appended. Every other member detects it on decryption, keeps it marked as rejected, and the signature names the author (RFC 0003).
- **Equivocations.** Two changes with the same author and sequence are an equivocation (RFC 0002). The relay reads the author sequence only to compare it with the cutoffs of revocations, so it appends both changes of an equivocation: both are validly signed, and refusing one would make the relay choose a winner. Members detect and report it (RFC 0002).
- **The order of dependencies.** They are encrypted (RFC 0002). The relay appends in arrival order, and members fold in any order.

Because every check works on public keys, signatures, hashes and control bodies, the relay, its operators and its backups never need, and never get, a key that decrypts content (principle 1). Nothing in this protocol carries a space key, a person key or plaintext to the relay: key envelopes, person-key records and space-key backups arrive wrapped, and the relay has no key to unwrap them.

**Revoked members.** A revocation, which removes a member or lowers its role, names a cutoff: the subject's highest author sequence that the revoking admin held when it wrote the revocation ([RFC 0008](0008-membership.md#the-cutoff)). The relay accepts the subject's changes at or below the cutoff, whenever they arrive and whoever forwards them, and refuses those above it that need the revoked right. Both numbers sit in signed, readable places, the cutoff in a control body and the author sequence in every header, so the relay and every member reach the same verdict without the encrypted clock. Two limits follow. A change the subject wrote before the revocation, but that the revoking admin had not yet received, lies above the cutoff: the relay refuses it, and members that receive it directly reject it too. And a revoked member can write a new change under a sequence number at or below its cutoff that it already used. That is an equivocation; it is accepted, and members detect and report it.

Refusing every change of a removed author from the removal on, by the relay's order, was not taken: members on an island do not have that order, and the relay cannot see when a change was written, so judging a removed member's change by when it arrived does not work either. Accepting changes of a removed author under key generations before the removal was not taken: a removed member could write under an old generation forever.

**Who may create a space.** The relay accepts a genesis from a member whose member certificate comes from an account on the relay operator's allowlist, or from an account whose admission holds ([Admit](#admit-present-an-admission-token)). It recognises the account by its **identity**: the recovery key that the account key statement in the certificate names, which a recovery or a lost device leaves as it is, and the account key for an account whose certificates carry no statement ([RFC 0015, "The account's identity"](0015-relay-admission.md#the-accounts-identity)). An entry that holds an account key also matches a certificate of that key, so a list made before accounts had a recovery key keeps working until each account's first recovery. A lost device keeps its old certificate, whose statement names the same recovery key with a lower number: the relay keeps, per identity, the highest statement number it has seen in a genesis, an add or an account key statement entry, and answers `not_allowed` to a genesis whose statement carries a lower one. An account that is not on the allowlist creates spaces under its admission while the admission has not lapsed and the count of spaces it created is below the admission's spaces; the count rises as an effect of the genesis append, so two devices of the account that push at once cannot exceed it ([RFC 0015, "How the relay takes it"](0015-relay-admission.md#how-the-relay-takes-it)). The relay goes through the allowlist first, then the admission, then the guest's one space below, so a listed account spends nothing of its admission (pm, 2026-11-23, NOC-469). The relay also accepts exactly one space from each account that is neither on the allowlist nor holds an admission but whose member already belongs to a space that an account on the allowlist created: that one space is the account's account space ([RFC 0010, "The account space"](0010-accounts.md#the-account-space)), which a guest's devices need once the guest pairs a second device (2026-11-12, NOC-286). The relay counts the spaces such an account created, by its identity, and answers `not_allowed` to a second one, as it does to any genesis from an account that is neither on the allowlist nor a member of such a space, because a relay must not become free storage for strangers and a bill for its operator. The relay cannot tell an account space from an app space, since the genesis seals the model id ([RFC 0008, "Genesis"](0008-membership.md#genesis)), and the rule does not need to: the SDK spends that one space on the account space, which it creates before any other space of such an account. Anyone who can reach the relay was not taken, nor anyone with an invitation code from the operator, nor a marker or an unsealed model id that would show the relay which space is an account space.

**The membership table** is `resolve` of the log, from the code the members run. A table the relay folds into its own format, independent of the log, was not taken: the membership table must be rebuildable from the log, and a second source of truth could disagree with the members' fold.

## What the relay sees

The relay holds no keys. Here is everything that can be learned anyway, stated plainly (principle 4). The relay itself learns it from the log and from the protocol, the same on every backend. The server the relay runs on, on AWS the provider and the account's operators, sees all of that and more, and what exactly depends on how the account is configured.

**What the relay learns from the log** (as RFC 0002, RFC 0003 and RFC 0008 define it):

- Which member ids are in which space, their public keys and member certificates, so which members belong to one account across spaces, and the sub-agent tree.
- Each member's role and when it changes, the cutoff of every revocation, which control changes each admin had seen when it wrote, and the generation graph. The relay reads them because it applies the membership rules ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)).
- For each key envelope, the member id it is for and the generation it carries, so when the space key rotates and who received each generation (RFC 0003).
- For each person-key record, its person-key id, its generation and the member id that wrote it, so how many people have personal data in the space, and when a record is added, re-wrapped or shredded. Never who the person is (RFC 0003).
- For each change: the space, the author's member id and sequence number, the suite, the key generation, the size of the frame and when the relay received it.
- For each shred entry, which person-key id was destroyed, which accounts signed it off, and which members acknowledged it (RFC 0003).
- For each space-key backup, its space, the account it is for, the generations it holds, the device that wrote it and when, so which spaces each account backs up. Never the key it holds ([RFC 0010, "Backing up a space's keys"](0010-accounts.md#backing-up-a-spaces-keys)).

**What the relay learns from the protocol**:

- **Who is online, and when.** Each connection is authenticated as one member id, so the relay knows when each member connects, for how long, and from which network address.
- **Which software each member runs**, from the optional client string in `hello`, such as `ncdb-rs/0.3`, and from the protocol versions it offers. Together with the network address, this can fingerprint a device.
- **What each member follows.** Which spaces each connection subscribes to, and from which cursor. A cursor shows how far behind a member is, and so roughly how long it was offline.
- **Who exchanged changes directly.** When a member uploads a change another member authored, the relay learns that the two met in island mode or forwarded through each other.
- **Upload and download sizes** of large changes, and when they happen.
- **When an account reads its backups,** with the certificate of the device that reads, its network address, and the spaces that device then reads without being a member: most often a recovery after a lost device.
- **Pairings through an account's mailbox** ([RFC 0019, "What the relay sees"](0019-pairing-through-the-relay.md#what-the-relay-sees)): that an account pairs through its mailbox, its mailbox record, and which of its devices follow the mailbox or send answers, when and from which network address; for each request and each wait, the identity it is for, the member id that posted it and that member's public keys, its network address, when it was posted, and whether it was answered, declined, withdrawn, replaced or lapsed, and when; which device of the account challenged a request, and the two positions it drew; which device of the account answered or declined; and pairings that did not happen. Every request and every answer has the same size, so the relay does not learn the kind or whether a database links its own account. It does learn which of the two ways a pairing took, a wait being the one-scan way.
- **Stored files** ([RFC 0022, "What the relay sees"](0022-files-and-images.md#what-the-relay-sees)): each stored file's id and padded size, which member uploaded it and when, and how many files and bytes each space holds; which member loaded which file, and when; roughly which change named a file, from the timing, since a writer uploads a file just before it pushes the change; and which spaces hold the same file, from each `file-copy`. Never a file's name, media type, true size, key or bytes, nor which object or field holds it.
- **The rhythm of work**, per member and per space: bursts of small changes look like typing; a large push after days of silence looks like a member coming back from offline work.

**What the server sees: AWS, and the account's operators.** Everything the relay learns, because the relay's code and tables run in the account, and in addition:

| What | Where | What it depends on |
| --- | --- | --- |
| Every connection, its network address, and the size and time of every message. | API Gateway | Seen while the connection lasts. It is written down only if API Gateway access logging is on; the log format decides whether the source address is in it, and the log retention below how long it stays. |
| The log of frames, the membership table, the person-key store, the space-key backups and the pairing mailboxes. | DynamoDB and S3 | Held for as long as the relay keeps them. |
| Which member id was connected when, and to which spaces it subscribed. | DynamoDB, the `connections` table | Removed when the connection closes by default; kept for a period the operator chooses (default 30 days) if the operator turns that on. |
| What the relay logs: member ids, space ids, change ids, identities, request ids, sizes, error codes and times. Never a frame, a payload, a key envelope, a person-key record, a sealed pairing request or answer, a mailbox record's bytes or other key material (GENESIS.md, "Never write content, keys or personal fields into logs"). | CloudWatch Logs | Kept 14 days by default, or any longer period the operator sets. |
| Earlier states of the tables, including person-key records a shred deleted, space-key backups an account deleted, and sealed pairing requests and answers. | DynamoDB point-in-time recovery | On, for 35 days ([Restores and the relay epoch](#restores-and-the-relay-epoch)). The records are wrapped; RFC 0003 states what follows from that. A deleted backup stays readable for 35 days to whoever holds both the recovery code and those states. An answer of a device carries the account key sealed to the new device, which v1 does not seal post-quantum ([RFC 0019, "What the relay sees"](0019-pairing-through-the-relay.md#what-the-relay-sees)). |
| Earlier versions of frames, uploads and stored files. | S3 versioning | Off. An operator who turns it on keeps deleted objects until their versions expire. |
| Which role or function called which AWS API. | CloudTrail | Management events are recorded by default. Data events, one per DynamoDB or S3 access, only if the operator turns them on. They name the relay's functions, not members. |

**What neither can see**: any content, the ordering metadata (clock, dependencies), whether a sealed change is content or a work order, the model, and which objects or fields a change touches (RFC 0002). A network address is personal data under the GDPR. The relay holds it while a connection is open, and the server keeps it only as the connection records and log retention below set.

**Connection records** exist by default only while the connection is open. An operator may need them for abuse investigation, so it can keep them after the connection ends, for a period it chooses; records always kept after the connection ends were not taken. **Logs** are kept 14 days by default, and any longer period the operator sets. In every setting they hold ids, sizes, error codes, times and, in access logs, network addresses, never content or key material, and they cost under 1 USD a month for a small team. 90 days was not taken, nor 1 day with no network addresses in any log.

## The backend interface

All checks live in one relay core, a Rust crate that every deployment links: a WebSocket server for SQLite and Postgres, Lambda functions on AWS. A backend only stores. It never checks a signature, a membership rule or a frame, so a backend cannot be the one that gets a check wrong, and the backends stay interchangeable. Checks inside each backend were not taken: three implementations of every security check, each able to get one wrong, and the backends would drift apart.

```rust
/// What every relay backend implements: SQLite, Postgres, DynamoDB with S3.
/// The relay core calls it only after every check has passed.
#[async_trait]
pub trait RelayStore {
    /// Append `entries` at positions head + 1, head + 2, ... if and only if the
    /// space's head is still `expected_head`, and apply `effects` (membership
    /// table updates, the one space of an account the relay does not list,
    /// the identity's highest statement number, its count of spaces created
    /// under its admission) in the same atomic step. Returns
    /// `HeadMoved(actual)` when another append got
    /// there first; the core then re-checks and retries. A change id that is
    /// already in the space's log is never appended twice: `Duplicate(position)`.
    async fn append(
        &self,
        space: SpaceId,
        expected_head: Position,
        entries: Vec<NewEntry>,   // change id, accepted at, author, kind, frame bytes
        effects: Vec<Effect>,
    ) -> Result<AppendOutcome, StoreError>;

    /// The entries after `after`, in position order, at most `limit`.
    async fn read(&self, space: SpaceId, after: Position, limit: u32)
        -> Result<Vec<Entry>, StoreError>;

    /// The head of the space's log, or None if the relay holds no such space.
    async fn head(&self, space: SpaceId) -> Result<Option<Position>, StoreError>;

    /// The position of a change id in the space's log, if it is there.
    async fn find(&self, space: SpaceId, change: ChangeId)
        -> Result<Option<Position>, StoreError>;

    /// The membership table: `resolve` of RFC 0008 over the space's control
    /// changes. Per member id that was ever in the space: its public keys and
    /// certificate, its grants with their from generations, the revocations
    /// with their cutoffs; per space: the generation graph. Written only
    /// through `append` effects.
    async fn member(&self, space: SpaceId, member: MemberId)
        -> Result<Option<MemberRecord>, StoreError>;
    async fn members_of(&self, member: MemberId) -> Result<Vec<SpaceId>, StoreError>;

    /// The admissions (RFC 0015): `admit` records an identity's until,
    /// spaces and admission key, replacing those of an earlier one and
    /// keeping its count of spaces created. The count rises only through
    /// the `AdmittedSpace` effect of a genesis append, which holds only while
    /// the count is below spaces; otherwise nothing of the append is applied.
    async fn admit(&self, identity: [u8; 32], admitted: Admitted) -> Result<(), StoreError>;
    async fn admission(&self, identity: [u8; 32])
        -> Result<Option<AdmissionRecord>, StoreError>;

    /// The person-key store (RFC 0003): opaque wrapped records.
    async fn person_keys(&self, space: SpaceId) -> Result<Vec<PersonKeyRecord>, StoreError>;
    /// Stores records the core has matched to their person-key entries,
    /// each replacing the record of its person-key id, if and only if every
    /// put still replaces the generation it names, and nothing otherwise:
    /// one atomic step, the way an append is conditional on the head. The
    /// puts apply in order, so a later put of one id replaces the generation
    /// of the earlier. Returns `Moved` when another put got there first; the
    /// core then re-checks and retries. There is no delete request: a record
    /// goes only through `delete_person_keys` once the relay accepted its
    /// shred entry (RFC 0008, "A shred is final when accepted").
    async fn put_person_keys(
        &self,
        space: SpaceId,
        puts: Vec<PersonKeyPut>,
    ) -> Result<PutOutcome, StoreError>;

    /// The relay epoch, and setting a new one, which a restore must do
    /// before the relay serves any request.
    async fn epoch(&self) -> Result<Epoch, StoreError>;
    async fn new_epoch(&self) -> Result<Epoch, StoreError>;

    /// Delete the person-key records of shred entries the relay accepted.
    async fn delete_person_keys(&self, space: SpaceId, ids: Vec<PersonKeyId>)
        -> Result<(), StoreError>;

    /// Large frames: an upload URL, and reading what was uploaded.
    async fn begin_upload(&self, space: SpaceId, size: u64) -> Result<Upload, StoreError>;
    async fn take_upload(&self, id: UploadId) -> Result<Vec<u8>, StoreError>;
}

/// A backend that serves the URLs of large changes itself, by token: the
/// WebSocket server on SQLite or Postgres. A backend whose URLs come from
/// elsewhere, such as presigned S3 URLs on AWS, implements only `RelayStore`
/// and keeps no tokens (2026-11-13, NOC-295; NOC-303).
#[async_trait]
pub trait TokenUrls: RelayStore {
    /// The upload a URL's token names, and filling it with its frame, once.
    async fn upload(&self, token: Token) -> Result<Option<(Upload, bool)>, StoreError>;
    async fn fill_upload(&self, token: Token, frame: Vec<u8>) -> Result<bool, StoreError>;
    /// A download token for one entry of the log, and the entry it names.
    async fn begin_download(&self, token: Token, space: SpaceId, position: Position,
        expires_at: u64, now: u64) -> Result<(), StoreError>;
    async fn download(&self, token: Token)
        -> Result<Option<(SpaceId, Position, u64)>, StoreError>;
}

/// A person-key record to store, and the generation of the stored record it
/// replaces, which the core checked it against: None when no record of its
/// person-key id is stored.
pub struct PersonKeyPut {
    pub record: PersonKeyRecord,
    pub replaces: Option<u64>,
}

/// What a put of person-key records did.
pub enum PutOutcome {
    /// Every record is stored.
    Stored,
    /// The stored record of `id` is not the one a put replaces: its
    /// generation is `stored`. Nothing was stored.
    Moved { id: PersonKeyId, stored: Option<u64> },
}

/// Delivers appended entries to subscribed connections, and `added` to a
/// member's open connections. In-process for a WebSocket server; through
/// API Gateway's connection API on AWS.
#[async_trait]
pub trait Notifier {
    async fn subscribe(&self, conn: ConnectionId, space: SpaceId) -> Result<(), StoreError>;
    async fn unsubscribe(&self, conn: ConnectionId, space: SpaceId) -> Result<(), StoreError>;
    async fn publish(&self, space: SpaceId, entries: &[Entry], head: Position)
        -> Result<(), StoreError>;
    /// Tells every open connection of `member` that it was added to `space`,
    /// after an append made it a current member there. Best-effort, like
    /// `publish`.
    async fn added(&self, member: MemberId, space: SpaceId) -> Result<(), StoreError>;
}
```

The pairing mailbox has a backend trait of its own, `PairingStore`, beside `RelayStore`, so that a backend that does not serve pairing yet still serves everything else. It holds what RFC 0019's "In the backend" lists ([RFC 0019, "In the backend"](0019-pairing-through-the-relay.md#in-the-backend)): the mailbox record of an identity, read and written only when none is stored or its statement number is higher than the stored one's; the open requests and waits of an identity, written only when the mailbox holds fewer than eight and its poster none, or when its poster holds a request or a wait, which the same write deletes and the count leaves out, read, given its positions and the member that challenged it only while it is open and has none, and closed with an answer, a decline or a withdrawal, only while open; and the deletion of what lapsed.

The rules every backend must keep:

- **Dense positions, without a gap and without a position used twice.** The append is conditional on the head, so two relay processes appending to one space at the same time cannot both win. The loser gets `HeadMoved` and the core retries. Positions from timestamps or a database sequence were not taken: timestamps tie and run backwards, and sequences leave gaps after a failed transaction, which look like a lost change (RFC 0002). Nor were positions from DynamoDB Streams' order, which is per shard and not dense, so it cannot serve as a cursor.
- **One change id, one position.** The check for a duplicate and the append are one atomic step.
- **An append and its effects are atomic.** A control change and the membership table change together or not at all. The deletion of a person-key record is not such an effect: the core requests it once the shred entry is appended and accepted (RFC 0008, "A shred is final when accepted").
- **A person-key put is conditional on the stored generation.** Each put names the generation of the stored record it replaces, none when no record of its person-key id is stored. The backend stores the request's records only if every one still replaces that generation, in one atomic step, and otherwise stores none and answers `Moved`. The core then reads the log and the records again, checks again and retries, up to the append's 64 tries before it answers `unavailable`. The condition is on the generation alone, because whether a record is acceptable depends on nothing else of the stored record: a re-wrap under the same generation stays acceptable whichever record of that generation is stored.
- **One space for an account the relay does not list.** The record that such an account created its one space ([What the relay checks](#what-the-relay-checks), "Who may create a space") is an effect of its genesis append, written only if the account has none yet; otherwise nothing of the append is applied, and the core refuses the genesis with `not_allowed`. Two devices of the account that push a genesis at once get one space between them (2026-11-13, #288).
- **Spaces within an admission.** The count of spaces an identity created under its admissions rises as an effect of its genesis append, which holds only while the count is below the admission's spaces; otherwise nothing of the append is applied, and the core refuses the genesis with `not_allowed`. Two devices of the account that push at once cannot exceed it (NOC-469).
- **Exact bytes.** A backend returns the frame byte for byte as it was appended.
- **Read your writes.** A read after a successful append sees the appended entries. A backend that answers `keys` from an index it reads eventually consistent, as the AWS backend does, tells from its control numbers and each space's count where the index lags behind the log and reads that range from the log consistently ([Joining a space](#joining-a-space)), so an answer holds every control change of the range it read.
- **A new epoch after any loss.** A backend restored from a backup, or one that may have lost appends for any other reason, draws a new epoch before it serves a request.
- **The pairing mailbox's writes are conditional.** A mailbox record is written only when it is newer; a request or a wait is written only when the mailbox holds fewer than eight and its poster none, or when its poster holds a request or a wait, which the same step deletes and the count leaves out, in one conditional step, as the backend appends at the next position only if nobody else did; a request's positions and the member that challenged it are set only while it is open and has none; and an answer, a decline or a withdrawal applies only while it is open. A request or a wait past its until is read as gone and counts against no limit.

One conformance test suite, run against every backend, holds these rules, so a new backend is interchangeable when it passes it. A backend that also serves the URLs of large changes itself, with `TokenUrls`, also passes that part of the suite, which tests uploads and downloads by token (NOC-303), and a backend that implements `PairingStore` passes the suite of the pairing mailbox. Beside the subscriptions a connection holds, the relay keeps which connections follow a mailbox: in process on a WebSocket server, in the `connections` table on AWS. How each backend keeps them:

| Rule | SQLite | Postgres | DynamoDB with S3 |
| --- | --- | --- | --- |
| Conditional append | One write transaction; the head is a row in `spaces`. | `UPDATE spaces SET head = head + n WHERE id = $1 AND head = $2`, then the inserts, in one transaction. | `TransactWriteItems`: a condition on the head item, plus the entry and change-id items (see [The AWS backend](#the-aws-backend)). |
| One change id, one position | A unique index on (space, change id). | A unique index on (space, change id). | A change-id item per change, put with `attribute_not_exists`, in the same transaction. |
| Conditional person-key put | One write transaction that reads each stored generation before it writes. | In one transaction, `UPDATE person_keys SET ... WHERE space = $1 AND id = $2 AND generation = $3`, or an insert where none is stored; a row count of zero rolls back and answers `Moved`. | `TransactWriteItems` with a condition expression on each item's generation in `person_keys`, or `attribute_not_exists` where none is stored. |
| One space per unlisted account | A row of `guest_spaces`, keyed by the account's identity, inserted in the append's transaction after a check that none is there. | The same table, with the identity as its primary key, inserted in the append's transaction. | An item of `spaces` under the account's 32-byte identity, put with `attribute_not_exists` in the append's transaction. (2026-11-13, #288) |
| Highest statement number per identity | A row of `statements`, raised with `MAX` in the append's transaction. | The same table, raised with `GREATEST` in the append's transaction. | An item of `spaces` under the identity and the byte `s`, updated in the append's transaction on the condition that the stored number is lower; when that condition fails, the transaction goes again without the update. (NOC-420) |
| Admission per identity | A row of `admissions`, keyed by the identity; `admit` upserts it and keeps `created`, and the append's transaction raises `created` after a check that it is below `spaces`. | The same table; the append raises `created` with `UPDATE ... WHERE created < spaces` in its transaction. | An item of `spaces` under the identity and the byte `a`; `admit` is an `UpdateItem` that keeps `created`, and the append raises it on the condition that it is below `spaces`. (NOC-469) |
| Control changes for `keys` | A partial index of the log on (space, position) that holds the control changes alone; the read visits them and none of the sealed rows between them. The index is read in the same transaction as the log, so it needs no numbering of its own. | The same partial index. | A `Query` on `log`'s global secondary index `controls`, which holds the control items alone. The index is read eventually consistent, so each control change carries a dense control number and each space counts them: the read sees from the numbers where the index lags and reads that range from the log consistently. Until a log written before the index is numbered, a `Query` on the log with a filter expression on `kind`, which reads and bills every item of the range ([Joining a space](#joining-a-space)). |
| Large frames | Kept inline. | Kept inline. | Frames above 8 KiB in S3, the entry points to them. |
| Pairing mailbox | Each conditional write in one conditional step. | Each conditional write in one conditional step. | The table `pairing`, its records, requests and waits partitioned by identity ([Tables and keys](#tables-and-keys)); each conditional write in one conditional step. |
| Notifier | In process. | In process, plus `LISTEN`/`NOTIFY` across relay processes. | API Gateway's connection API. |

## The AWS backend

The first backend runs serverless in the AWS account NoCentralDb-Prod ([the first relay backend runs on AWS](../../factory/decisions/2026-11-07-no-ticket-the-first-relay-backend-runs-on-aws.md)), in one region, eu-central-1 (Frankfurt): closer to the first users, and the metadata the relay keeps is personal data under the GDPR. It costs about 10 to 20 percent more than us-east-1, N. Virginia, which was not taken.

```text
member ──WebSocket──▶ API Gateway (WebSocket API)
                          │  $connect, $disconnect, $default routes
                          ▼
                      Lambda "relay" (Rust, arm64, the relay core)
                          │                         │
                          ▼                         ▼
                      DynamoDB                  S3 bucket "frames"
                      (log, changes, spaces,    (frames above 8 KiB,
                       members, person keys,     uploads, stored files)
                       uploads, files,
                       pairing, connections)
                          │
                          └──▶ API Gateway connection API: live entries to subscribers,
                               `added` to a member's connections
```

### Services

| Service | What it does | Why this one |
| --- | --- | --- |
| API Gateway, WebSocket API | Terminates TLS and WebSockets, holds the connections, invokes Lambda for each message, and lets Lambda send to any connection. | No server to run, and nothing to pay while nobody is connected. |
| Lambda | Runs the relay core, one invocation per incoming message. Rust on arm64, 256 MB. | The same core as every other deployment; pays per message. |
| DynamoDB, on-demand | Holds the log, the membership table, the person-key store, the space-key backups, uploads, the pairing mailboxes, and the connection table. | Conditional transactions give dense positions and atomic effects; no capacity to plan; point-in-time recovery. |
| S3 | Holds frames above 8 KiB, uploads and stored files. | Large items are cheaper there, and DynamoDB items stop at 400 KB. |
| CloudWatch | Logs (ids, sizes, codes, times; no content and no keys; retention as in [What the relay sees](#what-the-relay-sees)), metrics, alarms, and a budget alarm. | Built in. |

No VPC, no NAT gateway and no long-running server: all of these cost money while idle. AppSync, with GraphQL subscriptions, was not taken: a GraphQL schema around opaque bytes adds a layer with nothing to describe, and pricing per operation is no better. A long-running server on EC2 was not taken: it costs money while idle and needs patching; ECS Fargate is the long-running option if one is needed (see [What it costs](#what-it-costs)).

### Tables and keys

Every id is stored as bytes; positions are numbers. "PK" is the partition key, "SK" the sort key.

| Table | PK | SK | Attributes | Notes |
| --- | --- | --- | --- | --- |
| `log` | space id | position | change id, accepted at, author member id, kind, frame (inline) or S3 key and size; a control item also holds its position as `control_position` and its dense control number as `control_number` | One item per change. A pull is one `Query` on the space from `position > after`, in order. A global secondary index on space id, `controls`, sorted by `control_position` and carrying every attribute, holds the control items alone, since a sealed item has no `control_position`; `keys` reads it. DynamoDB reads such an index only eventually consistent, so the read compares the control numbers it gets with the space's count and reads what the index lacks from the log consistently ([Joining a space](#joining-a-space)). |
| `changes` | space id | change id | position | Makes "one change id, one position" a condition inside the append transaction. |
| `spaces` | space id | — | head, controls, suite, created at, creator, quotas | The head is the condition of every append. `controls` counts the space's control changes and rises in the same transaction, which gives each of them its dense control number, so a read of the control-only index knows how many it should find (NOC-833 Q1). A space whose head item holds no count was written before the numbers: its appends give none until the backfill numbers it. One reserved item holds the relay epoch: its key is the 5 bytes `epoch`, which no space id of 16 bytes can be (2026-11-12, #275). An account the relay does not list has one item under its 32-byte identity, with `guest_space`, the one space it created; neither a 16-byte space id nor the 5-byte `epoch` can be that key (2026-11-13, #288). The highest account key statement number the relay has seen for an identity is an item under the identity's 32 bytes and the byte `s`, with `statement` (NOC-420). An identity's admission is an item under the identity's 32 bytes and the byte `a`, with `until`, `spaces`, `admission_key` and `created` (NOC-469). A second reserved item, the 5 bytes `sweep`, holds where the orphan sweep stands: the last key a run visited, and when the last pass completed (2026-11-13, NOC-306; NOC-293). A third, the 5 bytes `index`, holds where the backfill of `controls` stands: the last space its scan started on, the space it is numbering with the position and number it reached, and whether the backfill is done. |
| `members` | space id | member id | signing key, agreement key, certificate, grants with their from generations, revocations with their cutoffs | Written only by an append's effects. A global secondary index on member id, `by_member`, sorted by space id and carrying `current`, answers "which spaces is this member in" in id order and leaves out former members without reading the table (2026-11-12, #275). DynamoDB reads such an index only eventually consistent, so `welcome` may miss a membership an append has just written; the member learns it from `added` or on its next connection. The space's generation graph is one item per generation under the same space id. |
| `person_keys` | space id | person-key id | generation, writer member id, wrapped record, signature | Written only after the core checked it against its person-key entry (RFC 0003, "The person key"; RFC 0008), in one `TransactWriteItems` with a condition expression on the generation it replaces; deleted only once the relay accepted its shred entry (RFC 0008, "A shred is final when accepted"). |
| `backups` | identity | space id | the backup's bytes | One item per space-key backup ([Space-key backups](#space-key-backups)), so the backups of an identity are one `Query`. |
| `uploads` | upload id | — | space id, member id, size, expires at, `ttl` | One item per upload a member began ([Large changes](#large-changes)), read consistently by the id a push names (2026-11-12, #275). Its frame goes straight to S3 through a presigned URL; a push takes it on the condition that its object holds exactly the declared size and that it is of that member and space. Each new upload deletes what expired, and the `ttl` attribute, in seconds, lets DynamoDB delete what no such sweep reached. A stored file's upload is an item of its own here, keyed by its space id and file id, 48 bytes, which no upload id of a large change can be, with space id, member id, size, each part's SHA-256 hash in order, began at, the S3 multipart upload's id and `ttl`, 7 days after it began ([How stored files go to S3](#how-stored-files-go-to-s3)); a takeover replaces the multipart upload's id. There is no table of tokens: the URLs of large changes are presigned S3 URLs, so the AWS backend serves none of its own (2026-11-13, NOC-295; NOC-303). |
| `files` | space id | file id | size, uploader member id, committed at | One item per committed stored file ([Stored files](#stored-files)), written by `file-commit` and `file-copy` in one transaction with the count of the space's stored bytes in its `spaces` item. |
| `pairing` | identity, and the lookup items' own keys (below) | one per record, request, wait and lookup item | under an identity: its mailbox record, the list of its open requests and waits, and each request or wait, by its request id, with its member, posted at, until, sealed bytes, its positions and the member that challenged it, whether it was answered or declined, and its answer; beside them, lookup items that find a request's identity by its request id, and a member's open request or wait anywhere on the relay; a time-to-live attribute | The accounts' pairing mailboxes ([The pairing mailbox](#the-pairing-mailbox)). The records, the requests and the waits are partitioned by identity, each request and wait with its until as a time-to-live attribute. Opening a request or a wait is one conditional step that holds the limits of one per member and eight per mailbox, and that deletes the request or wait a new one of the same member replaces. A challenge sets a request's positions on the condition that it is open and has none. An answer or a decline updates the request or wait on the condition that it is open, and a withdrawal deletes it, each in one conditional step that also takes it out of the mailbox and frees its member. |
| `connections` | connection id | space id | member id, connected at, expires at (TTL) | One item per subscription, plus one for the connection itself, and it records the mailbox the connection follows, if any. A global secondary index on space id finds a space's subscribers, a global secondary index on member id finds a member's connections, to send `added` and a pairing answer, and the relay finds a mailbox's followers by the mailbox they follow. TTL removes what a missed `$disconnect` leaves behind. An operator who keeps connection records keeps them after the connection ends, for the period it chose. |

An append of n changes is one `TransactWriteItems` with 2n + 1 items, plus effects: the conditional update of the head in `spaces`, and for each change a put in `log` and a put in `changes`, each with `attribute_not_exists`. DynamoDB allows 100 items per transaction, so a push of 32 changes fits with room for effects. A transaction that fails on the head condition is retried by the core after re-reading the head; a transaction that fails on a change id tells the core which change is a duplicate.

DynamoDB deletes a lapsed item of `pairing` by its time to live within days, not at once, so the relay treats an item past its until as gone. The relay deletes the lapsed requests and waits of one mailbox when it reads that mailbox ([The pairing mailbox](#the-pairing-mailbox), "How long a request lives"), with a `Query` of that mailbox's partition, never a scan of the table, and tells the followers of a request that lapsed open `pairing-closed` with `"lapsed"` then. A lapse in a mailbox that the relay does not read again is told to no follower, and its item goes by its time to live. One pairing costs a few writes and a few Lambda invocations, well under a cent, and nothing while nobody pairs besides one read per `ping`, of `connections`, which tells the relay whether the connection follows a mailbox. While a connection follows a mailbox, its `ping` also costs a `Query` of that mailbox's partition; it changes nothing in the ceiling on the project's own relay ([RFC 0015, "Abuse and cost"](0015-relay-admission.md#abuse-and-cost)). Point-in-time recovery keeps the table's earlier states for 35 days, so a backup holds sealed requests and sealed answers for that long ([What the relay sees](#what-the-relay-sees)).

One DynamoDB table for everything was not taken: it saves nothing at our size and makes access rules and capacity per purpose harder to reason about.

### How a space's log is partitioned

A space's log is one **item collection** in `log`: all items share the space id as partition key and are sorted by position. DynamoDB splits a large item collection across physical partitions by sort-key range on its own, and with no local secondary index there is no size limit on it. Pulls are range queries on one key, cheap and in order.

Different spaces spread across partitions by their random ids, so spaces never compete with each other. Within one space, every append updates the same head item, so a space's appends are serialised. Contended transactions on one item run at tens to hundreds per second; the implementation measures the exact figure. That is far above what a team's space writes, and members batch their changes into pushes. A space that needs more is a space that should be split into smaller spaces, which is how NoCentralDB scales rights anyway (RFC 0001).

### How large changes go to S3

- Every id in an S3 key is written in lowercase hex, as in the relay's logs, which is safe in any key (2026-11-12, #275).
- A frame above **8 KiB** is stored in S3 under `frames/<space id>/<change id>`, and its `log` item holds the key and the size. Below 8 KiB, the frame sits inline in the item. At current prices, a transactional DynamoDB write costs about as much per 4 KiB as one S3 PUT. Reads tip the balance further towards inline, because every member that pulls a frame from S3 pays for a GET, so the line sits at 8 KiB. Nearly every change stays inline (padding keeps most changes under 1 KiB), while large pastes go to S3. The threshold is a setting of the AWS backend, not part of the protocol.
- The relay writes the S3 object **before** the DynamoDB transaction. If the transaction fails, the object is an orphan, which a sweep deletes once it is a day old; a `log` item never points to a missing object. The sweep runs in bounded runs, each stopping before the function's timeout and continuing where the last stopped, and completes a pass over the bucket at least once a day however many frames it holds (NOC-293).
- Uploads go to `uploads/<upload id>` through a presigned PUT URL that expires after 15 minutes, with the size fixed in the signature. The relay checks the frame, copies it to its `frames/` key and deletes the upload. A lifecycle rule deletes uploads older than one day.
- Downloads are presigned GET URLs, valid for 5 minutes, so large frames never pass through Lambda on the way out.
- The bucket's CORS rule lets any origin `PUT` to `uploads/` and `GET` from `frames/`, so a browser can use the presigned URLs ([Large changes](#large-changes)).
- A stored file is an S3 multipart upload into the same bucket, finished under `files/<space id>/<file id>` ([How stored files go to S3](#how-stored-files-go-to-s3)).
- The bucket blocks all public access. S3's default server-side encryption is on, which protects nothing the frame's own encryption does not, but costs nothing.

All frames in S3 were not taken: an S3 PUT costs more than the DynamoDB write for a 1 KiB change, and every pull would need one GET per change. All frames in DynamoDB were not taken either: items stop at 400 KB, and a large frame costs two write units per KB in a transaction.

### How stored files go to S3

- **The upload.** `file-upload` begins an S3 multipart upload with `ChecksumAlgorithm=SHA256` and records it as an item in `uploads`. Each part's URL is a presigned `UploadPart` URL that signs the headers `content-length` and `x-amz-checksum-sha256`, the part's size and the SHA-256 hash the member computed. S3 refuses other bytes under the right checksum with `BadDigest`, and a request with another checksum, no checksum header or another length with `SignatureDoesNotMatch`, so the member sends exactly the part it announced.
- **The commit.** `file-commit` reads the parts with `ListParts`, which gives each part's `ChecksumSHA256`, the SHA-256 of its bytes, and its ETag. It computes the file id from the checksums, compares it and the size, and completes the upload with `CompleteMultipartUpload`, which takes each part's ETag and checksum from that list, so the member never reads an ETag. The object's own checksum is S3's composite one, the SHA-256 of the part hashes with the suffix `-N`, not the file id, whose input starts with `"nocentraldb/file-id"`; the relay compares its own computation and never S3's. The same transaction writes the `files` item and the count of the space's stored bytes in `spaces`.
- **The download** is a presigned GET URL, valid for 5 minutes; a member resumes with a `Range` request.
- **A copy** is S3's own copy, inside the bucket, under the other space's key.
- **Unfinished uploads.** A lifecycle rule aborts multipart uploads left unfinished for 7 days.
- **CORS.** The bucket's CORS rule covers `files/` as it covers `frames/`: any origin may `PUT` a part, with its checksum header, and `GET`, with `Range`.

Reading every upload in Lambda to hash it was not taken: a file of 1 GiB takes minutes of a function's time.

### Delivery to subscribers

After a successful append, the same Lambda invocation looks up the space's subscribers in `connections` and posts the new entries to each, through API Gateway's connection API. Delivery is best-effort: a post that fails is not retried. A member that misses an entry sees the gap at the next entry it receives, because entries carry dense positions and the head, and pulls the range. If no further entry comes, it catches up when it reconnects, which happens at the latest after 2 hours, when API Gateway closes every connection. Live delivery through DynamoDB Streams and a second Lambda was not taken.

When the append holds a control change that makes a member current in a space, the same invocation finds that member's connections through the global secondary index on member id in `connections` and posts `added` to each. It is as best-effort as live entries: a member that misses it learns of the space from `welcome` at its next reconnect, at the latest after 2 hours.

### Restores and the relay epoch

A restore from a backup, such as DynamoDB point-in-time recovery, brings back the relay as it was at the restore point. Every append after that point is gone from the relay, but not from the members. Without care, this breaks RFC 0002's dense positions:

- New appends would reuse the lost positions for different changes. A member whose cursor already passed those positions would skip the new changes and never notice.
- Members would not re-push their own lost changes, because those already carry a relay position.
- Person-key records that a later shred deleted would come back.

So a restore always ends with a **new relay epoch**, before the relay serves any request:

1. The operator restores the tables and keeps the relay closed until the restore has ended: a self-hosted relay stays stopped, and on AWS the stage stays closed. Keeping it closed is a step of the operator's runbook.
2. The operator ends the restore: `ncdb-relay end-restore --database <path>` on a self-hosted relay, run while the server is stopped, or the operator event `{"ncdb-relay":"end-restore"}` on the AWS relay function, which runs in several passes through the field `after`. It first re-applies the effects of every accepted shred entry in the restored log, so no record survives that a shred in the restored log deleted, and draws the new epoch last, so a new epoch means the restore has ended. Then the operator opens the relay.
3. Each member sees the new epoch in `welcome`, or gets `epoch_changed` on a `pull` or `subscribe`. It then treats every position it stored for this relay as unconfirmed, pulls each space from 0 and folds nothing new twice, because it recognises changes by their ids. Finally it pushes every change the relay lacks, in its local order: its own, and the ones it received from others. A change the relay refused stays refused through the new epoch, unless it was refused with `unknown_space`, `not_member` or `unsupported_suite` ([The errors](#the-errors)). The relay gives each change a position in the new epoch. Only the space's creator may push its genesis again: a space the relay does not hold accepts only its genesis, uploaded by its creator. A member that pushes the space before its creator did is refused with `unknown_space` or `not_member`; it pushes those changes again once the relay names the space for it, in `welcome` or `added`. The relay sends `added` when the creator's push makes the member current in the space again.
4. Shred entries appended after the restore point come back in step 3, when the first member that holds one re-pushes it. Their effects delete the restored person-key records again.

**What it does not do.** Until a member that holds a lost shred entry reconnects, the relay serves the person-key record it deleted. The record is wrapped under a space key, so only members of the space can open it. A member could equally have kept the key, as RFC 0003 says for relay backups. A restore also costs every member a full pull of every space it belongs to: about the size of the log, once. The same procedure applies to any loss of appends, not only to a restore. Point-in-time recovery for 35 days brings back the membership table and the person-key store before any member reconnects. Its price: a shredded person-key record stays in the backups for up to 35 days, wrapped, as RFC 0003 states, and about 0.20 USD a month for a small team. No backups, with members repopulating a lost relay, was not taken. Restoring a backup under the same epoch was not taken: positions would be reused for different changes, and members past them would skip changes silently. The relay does not refuse requests by itself while a restore has not ended; the operator keeps it closed. Drawing the epoch before re-applying the shreds was not taken: a pass that broke off would leave a new epoch although the restore had not ended.

**Stored files after a restore.** S3 has no point-in-time recovery, so after a restore the `files` table and the bucket can disagree ([RFC 0022, "Restores"](0022-files-and-images.md#restores)):

- **An object without a row,** a file committed after the restore point: `file-upload` finds the object, checks its parts' checksums against the id, and commits it without an upload. The orphan sweep leaves `files/` alone for 35 days after a new epoch, so members have time to claim their files.
- **A file the relay lost,** for any reason: a member that holds it uploads it again when it meets `file_missing`.

Deleting stored files is deferred (RFC 0022, step 6).

### What it does not do

- **No delivery guarantee faster than the next entry or the next reconnect.** A missed live entry is recovered then, not sooner, and a missed `added` at the next reconnect.
- **One region.** If the region fails, the relay is down, and members work in island mode until it is back (see [Island mode](#island-mode)). A second region would double the bill.
- **No relay-side compaction yet.** Without compaction, storage grows with every change. The compaction RFC will move old ranges to an archive.

## What it costs

These are rough monthly costs, from AWS's us-east-1 list prices as we know them in November 2026. eu-central-1 (Frankfurt) is about 10 to 20 percent more expensive. The numbers are not yet checked in the AWS pricing calculator for eu-central-1, so they are estimates, not quotes. Free tiers are left out.

Prices used: API Gateway WebSockets 1.00 USD per million messages (each up to 32 KB) and 0.25 USD per million connection minutes; Lambda on arm64 0.20 USD per million requests and 0.0000133 USD per GB-second; DynamoDB on demand 0.625 USD per million write request units and 0.125 USD per million read request units (a transactional write costs two units per KB), storage 0.25 USD per GB-month; S3 0.005 USD per thousand PUTs, 0.0004 USD per thousand GETs, 0.023 USD per GB-month; data transfer out 0.09 USD per GB after the first 100 GB; CloudWatch Logs 0.50 USD per GB.

One change of about 1 KiB, appended alone, costs 8 write units: 2 for the `log` item (frame and attributes are just over 1 KB), 1 for the `changes` item and 1 for the head update, doubled because it is a transaction. Batching several changes into one push shares the head update.

Telling a connected member that it was added changes neither table below by more than its rounding. The global secondary index on member id in `connections` adds one write unit to each connection item written: cents a month for a small team, and about 5 USD for 1,000 agents that reconnect 1 million times a month with three subscriptions each. An `added` message is one API Gateway message per open connection of the added member, as rare as members being added.

### Joining a space

A member that joins reads the space's control changes through `keys`, then pulls the whole log ([Keys and the person-key store](#keys-and-the-person-key-store)). The pull costs what it always cost. `keys` reads only the control changes, from an index that holds them apart from the sealed ones. The numbers below are for a space of 100,000 changes of about 1 KiB, about 200 of them control changes: ten members over four key generations, and about a hundred person-key entries.

- **On SQLite**, the index is a partial index of the log on space and position, for control changes alone. `keys` visits about 200 index entries and their rows, where reading the log's range would visit all 100,000 rows. The index takes about 40 bytes per control change. A database written before the index gains it when the relay opens it, in one pass over the log that costs time on the relay's disk and nothing else.
- **On DynamoDB**, the index is the global secondary index `controls` of `log` ([Tables and keys](#tables-and-keys)), which holds the control items alone. An index is read eventually consistent, at half a read unit per 4 KB. A join reads about 220 KB of control items. Each answer's `Query` rounds up to 4 KB and may read more items than the answer carries, which holds only those that fit into its message; each answer also reads the space's head item and at most two single-item queries on the index, to see whether the index lags. So `keys` costs between about 40 and 180 read units, at most about 0.000023 USD, while the index keeps up. When it still lags after the second read, an answer reads from the log each range the numbers show the index lacks: between two control changes the index holds, or from the last one it holds to the end of the answer's range. That costs at worst the whole range one answer may read, 10,000 positions on DynamoDB, about 2,750 read units, about 0.00034 USD. An answer reads each log position at most once, and the index a second time once for each lag it finds: the relay reads an answer in chunks, and a chunk that read the log keeps what the log gave past its own limit, and how far it read the range in full, for the next chunk of the same answer, which goes on from the index after that. The bound assumes that one handle on the store serves one answer at a time, as one Lambda invocation does. Only an answer whose range holds a control change the index lacks pays that, and under normal conditions the index lags only behind the newest appends, so a join pays it at most for its last answer. Read from the log with a filter expression, it read and billed every item of the range: about 110 MB, about 27,500 read units, about 0.0035 USD. The pull still reads about 27,500 read units. Each control change costs 2 more write units for its copy in the index, about 0.0000013 USD, and about 1.2 KB more storage; a sealed change costs nothing more.
- **The index lags, and the numbers close the gap.** DynamoDB propagates a write to a global secondary index "within a fraction of a second, under normal conditions" ([Using Global Secondary Indexes in DynamoDB](https://docs.aws.amazon.com/amazondynamodb/latest/developerguide/GSI.html)), so the index may lack a control change the log holds. Every control change therefore carries a dense control number, taken in the append's own transaction, and each space's head item counts them. The read sees from the numbers and the count where the index lags: a number missing between two it holds; a first number that does not follow the number of the last control change before the range; or, unless the answer is full, a last number short of the number the next control change carries, less one, or short of the count where no control change follows. It then reads the index once more after 100 ms, since an index that lags under normal conditions has caught up by then, and reads what is still missing from the log, consistently, as the range between the control changes it knows, and merges it in order. An answer holds every control change of the range it read, so it never moves past one it has not returned, and the member folds its own add with the whole causal past (2026-12-07, NOC-833 Q1; NOC-666). A strongly consistent copy of each control item in an item collection of its own was not taken: it adds a transactional write and a transaction item per control change, so a push of 32 control changes would no longer fit one transaction. A local secondary index was not taken either: it cannot be added to an existing table, and it limits a space's log to 10 GB. Accepting the lag was not taken: a joining member would judge its own add with a gap and write as a non-member for that while, which NOC-666 settled.
- **A table written before the numbers.** The stack adds the index to the existing `log` table, which DynamoDB builds online; it starts empty, since no item written before carries `control_position`. The operator then runs the backfill: it walks the spaces, and each space's control items in log order, giving each its `control_position` and its control number, and writes the space's count on its head item last, on the condition that the head has not moved since it read it. Each run stops when its time is spent and stores where it stopped in the reserved item `index` of `spaces`, so that the next run continues there. An append to a space the backfill has not numbered yet gives no numbers, so the backfill numbers each space in one order, its log's; once a space holds a count, its appends continue its numbers. A space created after the deploy is counted by its first append. Until a run reaches the end of the spaces, `keys` reads the log with the filter expression as before, and a space with no count is read from the log in any case, so a backfill stopped halfway changes nothing a member sees. The backfill costs one consistent read of each space's log range, about 0.03 USD per GB of log, and about 4 write units per control change written before the numbers. Tables made with the index need none.

Joins are rare beside writes, so neither table below changes by more than its rounding.

### A small team

Ten people with two devices each and ten agents, 30 members in 20 spaces of about 8 members each. Together they write 20,000 changes a day, 600,000 a month; each change reaches about 7 other members live.

| Item | Volume per month | Cost (USD) |
| --- | --- | --- |
| API Gateway messages | 0.6 M pushes, 0.6 M answers, 4.2 M live entries, 0.5 M pulls, subscribes and pings | 5.90 |
| API Gateway connection minutes | 30 members, 16 hours a day | 0.22 |
| Lambda | 0.9 M invocations, about 50 ms each | 0.30 |
| DynamoDB writes | 0.6 M changes × 8 units | 3.00 |
| DynamoDB reads | membership and subscriber lookups, pulls: about 1.5 M units | 0.19 |
| DynamoDB storage | 0.8 GB more each month | 0.20 per month of history |
| S3 | 1 % of changes above 8 KiB | 0.10 |
| CloudWatch Logs | about 1 GB | 0.50 |
| **Total** | | **about 10, rising to about 15 after a year of history** |

While nobody writes or connects, the relay costs only its storage: cents.

### 1,000 agents, each reading 1,000 times a minute

The reads are local, so the relay sees none of them: 1,000 × 1,000 reads a minute cost nothing on the relay (use case 4). The cost comes from what the agents write. We assume each agent writes **one change a minute** on average, around the clock, in spaces of about 10 members, all connected, so each change reaches 9 other members live. That is 43.2 million changes a month.

| Item | Volume per month | Cost (USD) |
| --- | --- | --- |
| API Gateway messages | 43.2 M pushes, 43.2 M answers, 389 M live entries, 1 M reconnects | 476 |
| API Gateway connection minutes | 1,000 agents, always connected: 43.2 M | 11 |
| Lambda | 44 M invocations, about 100 ms each with the fan-out | 23 |
| DynamoDB writes | 43.2 M changes × 8 units | 216 |
| DynamoDB reads | about 86 M units | 11 |
| DynamoDB storage | 56 GB more each month | 14 per month of history |
| S3 | 1 % of changes above 8 KiB | 4 |
| Data transfer out | about 390 GB of live entries | 27 |
| CloudWatch Logs | about 20 GB | 10 |
| **Total** | | **about 800, rising by about 14 for each month of history kept** |

The cost grows linearly with writes times the members each write reaches. At ten writes per agent per minute it is about ten times as much, around 8,000 USD a month. Live delivery through API Gateway is more than half of it. For comparison, a central database answering the same 1,000 × 1,000 reads a minute through API Gateway alone would pay about 43,000 USD a month for the 43 billion requests, before the database.

At this scale, a long-running WebSocket server on ECS Fargate behind a load balancer, with the same relay core and the same DynamoDB tables, pays no per-message price: roughly 60 USD for two tasks, 25 USD for the load balancer, plus the same DynamoDB, storage and transfer, about 370 USD in total. It costs about 45 USD a month even when idle, so it loses for a small team. Because the relay core is the same, switching is a deployment change, not a redesign. API Gateway and Lambda were chosen: about 10 USD a month for a small team and nothing while idle. The Fargate server was not taken for now: at least 45 USD a month, and about 370 USD in the 1,000-agent case.

## Island mode

**When the relay is unreachable**, nothing changes for reads and writes:

- Reads never touched the relay; they come from the local view.
- A write enters the member's local log at once, folded, with no relay position (RFC 0002). The SDK reports how many of the member's changes the relay has not confirmed yet.
- The member retries the connection with exponential backoff and jitter. Between two attempts it waits at most 5 s in a browser and in a Tauri app, and up to a few minutes as a native agent or the MCP host.
- When the network returns, the member does not wait out its backoff: it reconnects after a wait of 0 to 1 s, drawn at random, and the backoff starts over. In a browser or a Tauri app, the network returns when the page's `online` event fires and when a hidden page becomes visible again. Natively, it returns on a network change where the platform reports one; until the SDK sees such a change, a native member waits out its backoff. A connection that is up stays. An app has no option for the wait or the reconnect.
- Members that can reach each other directly, on one network, exchange changes with the same messages as with the relay: `push`, and `pull` or `subscribe` with the other member's own local positions as the cursor. A member that answers runs the same checks as the relay, plus decryption. How members find each other on one network is a later RFC.
- Membership changes and key rotations made on an island are control changes like any other. RFC 0003 says what happens when two islands rotate at the same time.

**On reconnect**, a member:

1. Authenticates and, for every space, **pulls** from its last confirmed cursor up to the head (from 0, if the relay epoch changed), folding as it goes. For a space it joins and holds no space key for, it first reads the control changes through `keys`. It recognises changes it already holds, for example from another member directly, by their ids.
2. **Pushes** every change in its log that has no relay position yet, in the order of its local log, in pushes of at most 32: its own changes and the ones it received directly from other members. Changes the relay already holds come back as `duplicate`, with their position.
3. Records the relay position of every change, and **subscribes** from its new cursor.

Pulling first lets the member fold a membership entry that removed it, which the relay's `not_member` carries, before it pushes, and spares the relay the uploads it already holds. Order on the relay does not matter for the result: every member folds the same set of changes to the same state, in any order (principle 2).

**What island mode does not do.**

- Changes made on an island reach the members on other islands only when a path exists again, through the relay or directly between members.
- The relay refuses a revoked author's changes above the revocation's cutoff, also when they were written on an island before the revocation (see [What the relay checks](#what-the-relay-checks)). Members reject them too, so the verdict is the same everywhere; the change stays in the logs of the members that hold it, and the SDK reports it ([RFC 0008, "The cutoff"](0008-membership.md#the-cutoff)).
- Nothing enforces one global truth at write time, on an island or off it (RFC 0001).
- A relay that comes back after losing data, restored from a backup or empty, draws a new relay epoch, and its members repopulate it by their pushes (see [Restores and the relay epoch](#restores-and-the-relay-epoch)). Members match changes by id (RFC 0002). How a space moves between relays on purpose is a later RFC.

## What this RFC needs from RFC 0002, RFC 0003 and RFC 0008

| Need | From | Status |
| --- | --- | --- |
| The relay can compute a change id, the author, the key generation, the kind and the suite from the frame alone. | RFC 0002 | Met by its header and change ids. |
| Control bodies (membership entries, key envelopes, key chain entries, shred entries) are readable by the relay and carry the public keys and certificate of an added member. | RFC 0002, RFC 0003 | Met: RFC 0003, "Sharing a space key with a new member", step 1 and 3. |
| A key envelope names the member id it is for and its generation, readable by the relay, so that `keys` can return a member's own envelopes. | RFC 0003 | Met: RFC 0003 lists both as clear metadata. |
| The first change of a space is a control change that names the creator as its first member, with its public keys, so the relay can accept a new space. | [RFC 0008](0008-membership.md#the-first-change-of-a-space) | Met: the genesis. |
| The membership rules the relay applies, the person-key entry, the cutoff and when an irreversible effect may happen. | [RFC 0008](0008-membership.md#how-the-relay-applies-the-rules) | Met. |
| The member's signing key signs the relay challenge, with its own context string. | RFC 0003 | Met: RFC 0003, "The member key". |
| Person-key entries with a commitment, signed person-key records, and shred entries with a second account's sign-off that the relay can verify. | RFC 0003 | Met: RFC 0003, "The person key". |
| Person-key records carry their person-key id, generation and writer member id outside the wrapping. | RFC 0003 | Met: RFC 0003, "The person key". |

## Agreement with GENESIS.md and RFC 0001

This RFC agrees with GENESIS.md and RFC 0001. It makes them, and RFC 0002, more precise in these points, each stated where the other text says it:

- **The relay sees more than RFC 0002's list.** [What the relay sees](#what-the-relay-sees) adds what the protocol shows (when each member is online, its client, its cursors, upload sizes), the person-key records, what the membership rules show, and what the server sees, with the AWS setting each item depends on; it keeps what the relay learns apart from what the server sees. RFC 0002's list, [What the relay can see, and what it cannot](0002-change-and-log-format.md#what-the-relay-can-see-and-what-it-cannot), links this one, and RFC 0001, GENESIS.md, use case 2 and the FAQ link both.
- **Use case 4, "at no cost".** The reads are free; the writes are not ([What it costs](#what-it-costs)). Use case 4 says "reads at no cost" and what the writes cost.
- **Use case 5, members on the same network.** This RFC defines the messages members exchange directly, but not how they find each other. Use case 5 says that is missing until that later RFC exists.
- **Who uploads.** The uploader must be an authenticated current member of the space; the author may still be any member. This narrows RFC 0002 without contradicting it, and RFC 0002 states it in ["On the relay"](0002-change-and-log-format.md#on-the-relay).

## Summary of the choices

| Question | This RFC's answer |
| --- | --- |
| How does a member talk to the relay? | One WebSocket connection, CBOR messages, authenticated by a challenge signed with its member key. |
| What can it do? | Push changes, pull from a cursor, subscribe to a space, read a space's control changes and its own key envelopes before the log, read and write the person-key store, keep an account's space-key backups, which a recovered device reads, with the spaces they back up, and carry sealed pairing requests and answers through an account's pairing mailbox. |
| What does the relay check? | Canonical frames, signatures, membership of author and uploader, membership rules, duplicates. All with public data. |
| What does it see? | Membership, who writes when and how much, who is online from where, who follows what, how many persons a space holds keys for. The server on AWS sees more, as its settings allow. No content. |
| How do backends stay interchangeable? | All checks in one core; backends implement one storage interface and pass one conformance suite. |
| How does it run on AWS? | API Gateway WebSockets, Lambda, DynamoDB on demand, S3 for frames above 8 KiB, in eu-central-1. |
| What does it cost? | About 10 USD a month for a small team; about 800 USD for 1,000 agents writing once a minute; nothing for local reads. |
| What if the relay is down? | Members keep working; on reconnect they pull, then push what the relay has not confirmed. |
| What if the relay is restored from a backup? | It draws a new epoch; members reset their cursors, pull and push what it lacks, and lost shreds are re-applied. |
| Who may keep a space-key backup? | A current member of the space whose certificate names the account; a new backup's generations are the stored one's or descend from them. Only a device of that account, under its newest account key statement, reads it. |
| Who may change the person-key store? | A current member, with a signed record for a person key the log names (RFC 0003, "The person key"); only a signed-off shred entry deletes one, or, for a provisional shred, the erasure decision that finalizes it, which the relay accepts no sooner than 7 days after the shred. |

## How this RFC relates to the others

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page), on the principles in [GENESIS.md](../../factory/GENESIS.md), and on [use cases](../use-cases.md) 2, 4, 5 and 7. It uses the change, the log and the cursor of [RFC 0002](0002-change-and-log-format.md) (NOC-6, decided) and the keys, membership entries, key envelopes and person-key store of [RFC 0003](0003-keys-and-cryptography.md) (NOC-7, decided), and the genesis, roles, cutoffs and person-key entry of [RFC 0008](0008-membership.md) (NOC-23, decided), without redefining them. It carries the pairing mailbox of [RFC 0019](0019-pairing-through-the-relay.md), whose messages, checks and table it states, while RFC 0019 decides what a request and an answer hold. Where this RFC needs something from either, it says so in [What this RFC needs from RFC 0002, RFC 0003 and RFC 0008](#what-this-rfc-needs-from-rfc-0002-rfc-0003-and-rfc-0008).

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0007` lists each decision whose topics name `rfc-0007`, with its date and its file.
