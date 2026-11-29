# RFC 0007: The relay protocol and its AWS backend

REQUEST FOR COMMENTS · NOVEMBER 2026 · ticket NOC-13

This RFC defines the relay: the protocol members use to push and pull a space's changes and to follow them live, the checks the relay runs before it appends a change, the interface every relay backend implements, and the first backend, serverless on AWS with DynamoDB and S3.

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page), and uses the change, the log and the cursor of [RFC 0002](0002-change-and-log-format.md) without redefining them; [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. The protocol, the relay core and the SQLite backend for local runs are built in `crates/ncdb-relay`. The AWS backend is built in `crates/ncdb-relay-aws` and `crates/ncdb-relay-lambda`, with its infrastructure in `infra/aws`, and deployed in the account NoCentralDb-Prod ([Deploying the relay to AWS](../relay-deploy.md)). The Postgres backend is not built, nor are changes exchanged directly between members in island mode, nor compaction, whose error is only reserved.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0007: The relay protocol and its AWS backend](https://github.com/nocentraldb/nocentraldb/discussions/147), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

GENESIS.md reserves the wire format for the owner, and anything that writes to AWS or raises the bill; the owner decided what this RFC says about each. Each choice below says why it was made and, where a reader would ask, which options were not taken.

## What this RFC does not cover

- **The bytes of a change and of the log.** RFC 0002. This RFC moves frames as opaque bytes, except for the header fields the relay reads.
- **Cryptography and keys.** [RFC 0003](0003-keys-and-cryptography.md). This RFC uses the member key to authenticate a connection, with its own context string, and invents no primitive. The protection of the person-key store and the key that authenticates a connection are RFC 0003's, in [The person key](0003-keys-and-cryptography.md#the-person-key) and [The member key](0003-keys-and-cryptography.md#the-member-key), because they are key handling.
- **Membership rules and roles.** Who may add or remove whom is [RFC 0008](0008-membership.md). The relay applies those rules, from the same code the members run; this RFC only says where.
- **Compaction and the archive.** A later RFC. This RFC reserves the error a member gets when its cursor points before a compacted range.
- **Finding members in island mode.** How two members on one network find each other is a later RFC. This RFC says which messages they exchange once connected.
- **Moving a space from one relay to another.** Use case 5 leaves it open, and so does this RFC; [Island mode](#island-mode) says what already works.
- **Adapters**, such as the EventBridge adapter of use case 7. An adapter is a member of the space, not part of the relay.

## Terms

| Term                                                                           | Meaning in this RFC                                                                                                                                                                                            |
| ------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Relay                                                                          | The service that stores each space's log of changes and hands it out. It holds no key that decrypts content.                                                                                                   |
| Backend                                                                        | The storage a relay runs on: SQLite, Postgres, or DynamoDB with S3.                                                                                                                                            |
| Member, space, change, header, payload, frame                                  | As in RFC 0002.                                                                                                                                                                                                |
| Membership entry, key envelope, key chain entry, shred entry, person-key store | As in RFC 0003. All but the person-key store are control changes (RFC 0002, kind 1).                                                                                                                           |
| Position                                                                       | RFC 0002's relay position: a dense integer per space, 1, 2, 3, ..., in the order the relay accepted the changes.                                                                                               |
| Cursor                                                                         | A position. "After cursor p" means the changes at positions p + 1 and up.                                                                                                                                      |
| Head                                                                           | The highest position in a space's log on the relay; 0 for an empty log.                                                                                                                                        |
| Relay epoch                                                                    | A random 16-byte id of the relay's current history. Positions are valid only within one epoch. The relay draws a new epoch whenever its stored log may have lost appends, such as after a restore from backup. |
| Connection                                                                     | One authenticated session between a member and the relay.                                                                                                                                                      |
| Uploader                                                                       | The member whose connection pushes a change. Often the author, but any member may forward another member's change.                                                                                             |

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
- **Key 2** holds the request id. Key 2 is absent when a message has none: `hello`, `challenge`, `auth`, `welcome`, `added`, and `entries` sent live for a subscription.
- **Every other field** takes the keys 3, 4, … in the order this RFC lists it in the message.
- **A nested map**, such as a push result or a log entry, numbers its fields from 1, in the order this RFC lists them.
- **Message types and error codes are text**, never numbers.

One rule a reader derives from the RFC gives compact CBOR, in the same shape as the error map. Text keys for every field, such as `"space"` and `"frames"`, were not taken: easier to read in a capture, but larger in every message and unlike the error map. Numbers picked by hand for each message, with gaps for future fields, were not taken either: CBOR maps already grow by adding keys at the end, and hand-picked numbers leave more to review.

| Message           | Direction      | Keys after key 1                            |
| ----------------- | -------------- | ------------------------------------------- |
| `hello`           | member → relay | 3 versions, 4 client                        |
| `challenge`       | relay → member | 3 version, 4 relay id, 5 nonce, 6 limits    |
| `auth`            | member → relay | 3 signing key, 4 agreement key, 5 signature |
| `welcome`         | relay → member | 3 member id, 4 relay epoch, 5 spaces        |
| `push`            | member → relay | 2 req, 3 space, 4 frames                    |
| `pushed`          | relay → member | 2 req, 3 results                            |
| `pull`            | member → relay | 2 req, 3 space, 4 epoch, 5 after, 6 limit   |
| `entries`         | relay → member | 2 req, 3 space, 4 entries, 5 head           |
| `subscribe`       | member → relay | 2 req, 3 space, 4 epoch, 5 after            |
| `unsubscribe`     | member → relay | 2 req, 3 space                              |
| `added`           | relay → member | 3 space                                     |
| `keys`            | member → relay | 2 req, 3 space                              |
| `keys`            | relay → member | 2 req, 3 space, 4 envelopes, 5 chain        |
| `person-keys`     | member → relay | 2 req, 3 space                              |
| `person-keys`     | relay → member | 2 req, 3 space, 4 records                   |
| `put-person-keys` | member → relay | 2 req, 3 space, 4 records                   |
| `ok`              | relay → member | 2 req                                       |
| `upload`          | member → relay | 2 req, 3 space, 4 size                      |
| `upload`          | relay → member | 2 req, 3 id, 4 url                          |
| `admit`           | member → relay | 2 req, 3 admission                          |
| `ping`            | member → relay | 2 req                                       |
| `pong`            | relay → member | 2 req                                       |
| `error`           | relay → member | 2 req, 3 code, 4 retry after, 5 removal     |

| Map                | Keys                                                                      | Where                                                                                                          |
| ------------------ | ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `limits`           | 1 largest message, 2 changes per push, 3 largest frame                    | `challenge`, key 6                                                                                             |
| `upload reference` | 1 upload id                                                               | An element of `push`'s frames, in place of a frame's bytes                                                     |
| `result`           | 1 accepted position, 2 duplicate position, 3 rejected code                | An element of `pushed`'s results; it holds exactly one of the three keys                                       |
| `entry`            | 1 position, 2 accepted at, 3 frame or download                            | An element of `entries`' entries, and of `keys`' envelopes and chain; `error`'s removal, always with its frame |
| `download`         | 1 url, 2 size                                                             | An entry's key 3, in place of a frame's bytes                                                                  |
| `record`           | 1 person-key id, 2 generation, 3 writer member id, 4 wrapped, 5 signature | An element of `person-keys`' and `put-person-keys`' records                                                    |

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

- `admit` carries an admission token, the canonical CBOR map that an app's backend signed with its admission key ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)), as bytes. The SDK reads the token's text form, `ncdb-admit-1:`, and sends the map; it refuses a text that is not one before anything reaches the relay (pm, 2026-11-23, NOC-469).
- A member sends it after `auth`, as any request. The relay answers `malformed` when the bytes are not an admission's canonical map, and `not_allowed` when the admission names another relay id, verifies under none of the admission keys the operator configured (`NCDB_ADMISSION_KEYS` on AWS, `--admission-key` on a self-hosted `ncdb-relay`; 2026-11-27, NOC-516), or has lapsed by the relay's clock: it holds while the clock, in milliseconds, is below its until × 1000 (pm, 2026-11-23, NOC-469).
- Otherwise the relay records, under the admission's identity, its until, its spaces and the admission key that signed it, and answers `ok`. A later admission for the same identity replaces those three and keeps the count of spaces the identity created under its admissions, so an app renews an admission or raises its spaces by issuing a new one, and renewing grants no new spaces (2026-11-23, NOC-493).
- The admission gates only the creation of spaces ([What the relay checks](#what-the-relay-checks), "Who may create a space"). Its identity's spaces keep working when it lapses.

**What it does not do.** An admission carries no time of issue, so the relay cannot tell an older admission from a newer one: a member that kept an older admission that has not lapsed can present it again and get back that admission's spaces and until, even when the app's newest one grants fewer or lapses sooner. The app bounds this by the until it chooses (2026-11-23, NOC-493). An admission does not prove that its presenter holds the identity; it admits only geneses whose certificate names that identity ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)).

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

A cursor is valid only in the epoch it was taken in. A `pull` or `subscribe` that names another epoch gets `epoch_changed`, never entries. A member that has never pulled a space starts at cursor 0. A member that joins a space pulls the whole log, as RFC 0003 requires, so that it can walk the key chain and decrypt the full history.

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

Key envelopes and key chain entries are control changes, so they arrive with the log. Two requests let a member find its keys without reading the whole log first, and keep the person-key store that RFC 0003 puts on the relay:

```text
member → relay   keys              {req, space}
relay  → member  keys              {req, space, envelopes: [entry], chain: [entry]}
                                   the key envelopes addressed to this member id, and the key chain entries

member → relay   person-keys       {req, space}
relay  → member  person-keys       {req, space, records: [record, ...]}
member → relay   put-person-keys   {req, space, records: [record, ...]}
relay  → member  ok                {req}

record = {person-key id, generation, writer member id, wrapped, signature}
```

The store follows [RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key). The relay cannot see inside a wrapped person key, so it relies on what sits outside the wrapping and on the log:

- **The log names every person key.** A member that creates or re-wraps a person-key record appends a **person-key entry**, a control change. It holds the person-key id, the commitment to the key (RFC 0003), the generation the record is wrapped under and the SHA-256 hash of the record. [RFC 0008](0008-membership.md#person-key-entry) defines the entry.
- **Every record is signed.** A record carries the person-key id, the generation it is wrapped under and the member id of its writer in the clear. The writer signs it with its member key, with the context string `"nocentraldb/person-key-record"`.
- **The relay accepts a record only under four conditions.** Its uploader is a current member. Its signature verifies against the writer's key, even if the writer has since left the space. Its person-key id is named by a person-key entry in the log whose generation and record hash match it, and destroyed by no shred entry. Its generation is the stored record's generation or descends from it in the generation graph ([RFC 0008](0008-membership.md#how-the-relay-applies-the-rules)). Otherwise the relay answers `bad_record`. The check and the write are one step: the backend stores the records only if the stored records are still the ones they were checked against, so two members that put a record of one person key at the same time cannot both replace the generation each of them checked against ([The backend interface](#the-backend-interface)).
- **Members check the commitment.** A member accepts a record only if the signature verifies and the unwrapped key matches the commitment in the log. A relay that swaps records is caught, and the signature names who wrote each record.
- **A writer who has since left.** The relay accepts a record whose writer's signature verifies even if that writer has since left; the uploader must still be a current member, and members still check the commitment after unwrapping. A re-wrap written before a removal stays valid this way, and a removal does not strand a key.
- **Nothing deletes a record except a shred entry.** There is no delete request. The relay deletes a record only after it appended a verified shred entry for its person-key id. The entry must be signed by a current member and signed off by the account key of a second account (RFC 0003, narrowed by RFC 0008). The relay deletes the record as soon as it accepts the shred entry, by the same rule as on a member: no later change can reject an accepted shred ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)). A provisional shred, which a space with one account signs off itself, deletes its record only once the relay accepts the erasure decision that finalizes it, no sooner than 7 days after the shred ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)).

**What this does not prevent.** A member of the space can still upload a record whose wrapped key does not match the commitment. Every member then rejects that record and reports its writer, and any member that still holds the key writes a correct one. Until then, new members cannot open that person's fields. A member could equally have leaked the person key itself (RFC 0003). Unsigned person-key records that any member may overwrite or delete were not taken: one member could erase a person's data without the second account's sign-off, or swap a key unnoticed ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).

### Large changes

A change whose frame does not fit into one message, such as a large paste into a rich-text field, travels through object storage:

```text
member → relay   upload    {req, space, size}
relay  → member  upload    {req, id, url}               a one-time upload URL, valid for 15 minutes
member → (url)   PUT the frame bytes
member → relay   push      {req, space, frames: [{upload: id}]}
```

The relay reads the uploaded bytes and checks them like any other frame. On a pull, a large entry carries a short-lived download URL instead of the frame. The largest frame the relay accepts is a protocol limit too: 16 MiB, large enough for rich-text pastes with images inlined, small enough that one change cannot block a member's pull. A change at the 16 MiB limit fits in 256 MiB of core memory, natively and in a browser tab's WebAssembly memory. Files are a later RFC. 4 MiB was not taken, nor no limit with multipart uploads. The SDK never writes a change above the limit: it splits a larger write, between objects only, into several changes, and refuses one operation or one object that alone would exceed it with `tooLarge` before anything is written. A split write is not atomic on other members: the parts reach them one by one, and the relay may refuse one part while the others stand ([RFC 0009, "One write, one change"](0009-sdk-api.md#one-write-one-change); 2026-11-23, NOC-431).

The upload and download URLs answer CORS for any origin, the browser's preflight of the `PUT` included, so an app in a browser reaches them with `fetch()`. A URL is a one-time capability, valid for minutes, and carries no cookie, so an origin gains nothing by it that the URL's holder did not already have. Refusing large changes in the browser was not taken: a large paste would then sync from every device but a browser.

### Liveness

The member sends `ping {req}` when its connection has been idle for 5 minutes, and the relay answers `pong {req}`. A relay may close any connection at any time (API Gateway closes every connection after 2 hours); the member reconnects, authenticates again and resubscribes from its cursors. Reconnects back off with jitter, so 1,000 agents do not reconnect in the same second after an outage.

### The errors

Every error is a CBOR map `{1: "error", 2: req, 3: code, 4: retry after (seconds, optional), 5: removal (optional)}`, or a `rejected` result inside `pushed`. An error names the code, and for a rejected frame its position in the push. It carries a frame in one case only: when the relay answers a pull or a subscription with `not_member` or `removed_member`, and the member asking was a member whom an accepted control change removed, key 5 holds that change's entry, `{1: position, 2: accepted at, 3: frame}`. It is the member's latest accepted removal, as `resolve` of the space's control changes gives it. The relay reveals nothing else of the space to a former member, and a member id the space never held gets the error alone. A removal is a small control change; one whose frame would not fit into the message is left out, and the error goes without it. A pull and a subscription carry the removal each time they are refused, so a member removed while offline receives it on reconnect, when it pulls first (see [Island mode](#island-mode)), as one connected when it was removed receives it at the end of its subscription.

| Code                  | When                                                                                                                                                                                                                                                                                                     | What the member does                                                                                                                                                                                                                                                                                                                                                                                                      |
| --------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `unsupported_version` | The relay speaks none of the member's protocol versions.                                                                                                                                                                                                                                                 | Upgrade. Keep working in island mode.                                                                                                                                                                                                                                                                                                                                                                                     |
| `unauthenticated`     | A request arrived before a valid `auth`, or the signature was wrong.                                                                                                                                                                                                                                     | Reconnect and authenticate.                                                                                                                                                                                                                                                                                                                                                                                               |
| `not_member`          | The connection's member id is not a current member of the space.                                                                                                                                                                                                                                         | Fold the removal at key 5, if the error carries one, record its position and leave the cursor where it is; then stop syncing the space. The SDK reports it, and the member's own changes above the cutoff as rejected.                                                                                                                                                                                                    |
| `removed_member`      | The member was removed from the space while it followed it; sent once, with the removal at key 5, then the subscription ends.                                                                                                                                                                            | As `not_member`: the member folds its removal and keeps its local copy (RFC 0003).                                                                                                                                                                                                                                                                                                                                        |
| `unknown_space`       | The relay holds no log for this space id.                                                                                                                                                                                                                                                                | Create the space, or check the id.                                                                                                                                                                                                                                                                                                                                                                                        |
| `space_exists`        | A space-creating change names a space the relay already holds.                                                                                                                                                                                                                                           | Choose a new space id.                                                                                                                                                                                                                                                                                                                                                                                                    |
| `not_allowed`         | The member may not create spaces on this relay (see [What the relay checks](#what-the-relay-checks)), or the relay does not take the admission of an `admit` (see [Admit](#admit-present-an-admission-token)).                                                                                           | The SDK reports it.                                                                                                                                                                                                                                                                                                                                                                                                       |
| `malformed`           | The frame is not well-formed or not canonical CBOR (RFC 0002), or the bytes of an `admit` are not an admission's canonical map.                                                                                                                                                                          | Report it as a bug; never retry the same bytes.                                                                                                                                                                                                                                                                                                                                                                           |
| `too_large`           | The frame exceeds the largest frame the relay accepts.                                                                                                                                                                                                                                                   | The SDK reports it; the change stays local. The SDK's own writes never meet it, since it splits or refuses a write above the limit ([Large changes](#large-changes)); a change of another client may.                                                                                                                                                                                                                     |
| `unsupported_suite`   | The relay does not know the change's suite and so cannot verify its signature.                                                                                                                                                                                                                           | Keep the change local until the relay is upgraded.                                                                                                                                                                                                                                                                                                                                                                        |
| `bad_signature`       | The signature does not verify against the author's signing key.                                                                                                                                                                                                                                          | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `author_not_member`   | The author holds no grant that writes under the change's generation, or the change's author sequence lies above the cutoff of a revocation (RFC 0008).                                                                                                                                                   | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `membership_rule`     | A control change breaks the membership rules (RFC 0008).                                                                                                                                                                                                                                                 | Record the relay's refusal and check the change again ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). Push it to this relay again only once its own fold newly accepts it after a control change arrived ([RFC 0008, "How the relay applies the rules"](0008-membership.md#how-the-relay-applies-the-rules)). |
| `too_early`           | An erasure decision that finalizes a provisional shred arrived less than 7 days, by the relay's clock, after the relay accepted that shred ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account); 2026-11-11, NOC-230). | Keep the change, and push it to this relay again once 7 days have passed since the shred: the one refusal a member retries without a new control change. The SDK retries later.                                                                                                                                                                                                                                           |
| `epoch_changed`       | The cursor belongs to an earlier relay epoch, for example after a restore.                                                                                                                                                                                                                               | Treat every stored position of this relay as unconfirmed, pull from 0, push every change the relay lacks (see [Restores and the relay epoch](#restores-and-the-relay-epoch)).                                                                                                                                                                                                                                             |
| `bad_record`          | A person-key record is unsigned or badly signed, has no person-key entry with its generation and record hash, names a person-key id a shred entry destroyed, or would replace a record whose generation it does not descend from.                                                                        | Report it as a bug; never retry the same record.                                                                                                                                                                                                                                                                                                                                                                          |
| `compacted`           | The cursor points before a range moved into the archive (the compaction RFC).                                                                                                                                                                                                                            | Fetch the archive, then pull from its end.                                                                                                                                                                                                                                                                                                                                                                                |
| `bad_cursor`          | The cursor is negative or above the head.                                                                                                                                                                                                                                                                | Pull from 0 or from the last confirmed position.                                                                                                                                                                                                                                                                                                                                                                          |
| `rate_limited`        | The member or the space exceeded its quota.                                                                                                                                                                                                                                                              | Retry after the given time.                                                                                                                                                                                                                                                                                                                                                                                               |
| `unavailable`         | The backend failed or timed out.                                                                                                                                                                                                                                                                         | Retry with backoff. Nothing was appended.                                                                                                                                                                                                                                                                                                                                                                                 |

A change the relay refuses is not dropped by the member. If the member already folded it, it stays folded. The member records the relay's refusal next to the change, does not push it to that relay again, and checks the change again against its own control changes ([RFC 0002, "A change the relay refuses after the member folded it"](0002-change-and-log-format.md#a-change-the-relay-refuses-after-the-member-folded-it)). The SDK reports the refusal (principle 3). A `rejected` result for one change says nothing about the others in the same push.

## What the relay checks

The relay runs every check below in its core, the same on every backend, before the backend appends anything.

| Check                                                                                                                                                        | With which data                                                                                                                                                                                                                                   | Why it needs no content key                                                                                                                                                |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The connection holds the member key it claims.                                                                                                               | The two public keys and the signature in `auth`, against the relay's nonce.                                                                                                                                                                       | Signature verification uses only the public key.                                                                                                                           |
| The uploader may write to the space.                                                                                                                         | The membership table: the connection's member id is a current member.                                                                                                                                                                             | Membership comes from membership entries, which are control changes: signed, not encrypted.                                                                                |
| The frame is well-formed and canonical.                                                                                                                      | The frame bytes: decode, re-encode, compare (RFC 0002).                                                                                                                                                                                           | Structure, not content. The payload is a byte string the relay never opens.                                                                                                |
| The frame is not too large.                                                                                                                                  | Its length.                                                                                                                                                                                                                                       |                                                                                                                                                                            |
| The relay knows the suite.                                                                                                                                   | Header key 8, the suite id.                                                                                                                                                                                                                       | It is a number in the signed header.                                                                                                                                       |
| The signature is valid.                                                                                                                                      | The author's public signing key, from the membership table, and the signed header bytes (RFC 0003, Ed25519, strict verification).                                                                                                                 | Encrypt-then-sign: the signature covers the ciphertext, so it verifies without decrypting (RFC 0003).                                                                      |
| A sealed change's author may write it.                                                                                                                       | The header's author, author sequence and generation, against the membership table: the author's grants with their from generations, the revocations with their cutoffs, and the generation graph ([RFC 0008](0008-membership.md#sealed-changes)). | Numbers in signed headers and control bodies; nothing is decrypted.                                                                                                        |
| A control change obeys the membership rules.                                                                                                                 | `resolve` of [RFC 0008](0008-membership.md#how-the-relay-applies-the-rules) over the relay's log plus the change, the same code the members run; the control body, which RFC 0002 makes readable to the relay.                                    | Control bodies carry ids, public keys, wrapped keys and shred ids, never content. A key envelope is HPKE ciphertext to one member; the relay stores it and cannot open it. |
| A person-key record is acceptable (RFC 0003, "The person key").                                                                                              | The writer's signature over the record's clear fields and wrapped bytes; the person-key entries and shred entries in the log; the generation of the stored record.                                                                                | Signature verification and ids only. The relay never unwraps the record; the commitment is checked by members.                                                             |
| A shred entry is signed by a current member and signed off by a second account, or provisionally by the performer's own account in a space with one account. | The member's signature, and the account key signature, against the member certificates in the membership table (RFC 0003, RFC 0008).                                                                                                              | Signature verification uses only public keys.                                                                                                                              |
| An erasure decision that finalizes a provisional shred comes no sooner than 7 days after the relay accepted the shred; otherwise `too_early`.                | The shred's change id in the decision, and the time the relay accepted the shred, which the `log` table already keeps as "accepted at" (2026-11-11, NOC-230).                                                                                     | A change id and a time of the relay's own.                                                                                                                                 |
| The change is not already in the log.                                                                                                                        | The change id, which the relay computes from the frame (RFC 0002).                                                                                                                                                                                | A hash of the bytes.                                                                                                                                                       |
| The reader may read the space.                                                                                                                               | The membership table, on every pull, subscribe, keys and person-keys request.                                                                                                                                                                     | As above.                                                                                                                                                                  |

**A change the log already holds.** The relay looks for the change id first. When the log holds it and the change's author is the uploader, the answer is `duplicate`, before the uploader and membership checks. A member whose own leave was appended, but whose answer was lost, then gets the position it pushed for, as "Push" promises: a push is idempotent (NOC-276). The author already holds the change, so it learns only the position its first push would have told it. When the uploader is not the author, the uploader must be a current member first, so a former member learns nothing about other members' changes, not even whether the relay holds them.

What the relay **does not** check, because it cannot without reading content, and what follows from that:

- **Whether a sealed payload decrypts**, or what it says. A member that writes garbage under a valid signature gets it appended. Every other member detects it on decryption, keeps it marked as rejected, and the signature names the author (RFC 0003).
- **Equivocations.** Two changes with the same author and sequence are an equivocation (RFC 0002). The relay reads the author sequence only to compare it with the cutoffs of revocations, so it appends both changes of an equivocation: both are validly signed, and refusing one would make the relay choose a winner. Members detect and report it (RFC 0002).
- **The order of dependencies.** They are encrypted (RFC 0002). The relay appends in arrival order, and members fold in any order.

Because every check works on public keys, signatures, hashes and control bodies, the relay, its operators and its backups never need, and never get, a key that decrypts content (principle 1). Nothing in this protocol carries a space key, a person key or plaintext to the relay: key envelopes and person-key records arrive wrapped, and the relay has no key to unwrap them.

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

**What the relay learns from the protocol**:

- **Who is online, and when.** Each connection is authenticated as one member id, so the relay knows when each member connects, for how long, and from which network address.
- **Which software each member runs**, from the optional client string in `hello`, such as `ncdb-rs/0.3`, and from the protocol versions it offers. Together with the network address, this can fingerprint a device.
- **What each member follows.** Which spaces each connection subscribes to, and from which cursor. A cursor shows how far behind a member is, and so roughly how long it was offline.
- **Who exchanged changes directly.** When a member uploads a change another member authored, the relay learns that the two met in island mode or forwarded through each other.
- **Upload and download sizes** of large changes, and when they happen.
- **The rhythm of work**, per member and per space: bursts of small changes look like typing; a large push after days of silence looks like a member coming back from offline work.

**What the server sees: AWS, and the account's operators.** Everything the relay learns, because the relay's code and tables run in the account, and in addition:

| What                                                                                                                                                                                                                                              | Where                             | What it depends on                                                                                                                                                                                       |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Every connection, its network address, and the size and time of every message.                                                                                                                                                                    | API Gateway                       | Seen while the connection lasts. It is written down only if API Gateway access logging is on; the log format decides whether the source address is in it, and the log retention below how long it stays. |
| The log of frames, the membership table and the person-key store.                                                                                                                                                                                 | DynamoDB and S3                   | Held for as long as the relay keeps them.                                                                                                                                                                |
| Which member id was connected when, and to which spaces it subscribed.                                                                                                                                                                            | DynamoDB, the `connections` table | Removed when the connection closes by default; kept for a period the operator chooses (default 30 days) if the operator turns that on.                                                                   |
| What the relay logs: member ids, space ids, change ids, sizes, error codes and times. Never a frame, a payload, a key envelope, a person-key record or other key material (GENESIS.md, "Never write content, keys or personal fields into logs"). | CloudWatch Logs                   | Kept 14 days by default, or any longer period the operator sets.                                                                                                                                         |
| Earlier states of the tables, including person-key records a shred deleted.                                                                                                                                                                       | DynamoDB point-in-time recovery   | On, for 35 days ([Restores and the relay epoch](#restores-and-the-relay-epoch)). The records are wrapped; RFC 0003 states what follows from that.                                                        |
| Earlier versions of frames and uploads.                                                                                                                                                                                                           | S3 versioning                     | Off. An operator who turns it on keeps deleted objects until their versions expire.                                                                                                                      |
| Which role or function called which AWS API.                                                                                                                                                                                                      | CloudTrail                        | Management events are recorded by default. Data events, one per DynamoDB or S3 access, only if the operator turns them on. They name the relay's functions, not members.                                 |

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
    /// table updates, person-key record deletions for shred entries) in the
    /// same atomic step. Returns `HeadMoved(actual)` when another append got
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

The rules every backend must keep:

- **Dense positions, without a gap and without a position used twice.** The append is conditional on the head, so two relay processes appending to one space at the same time cannot both win. The loser gets `HeadMoved` and the core retries. Positions from timestamps or a database sequence were not taken: timestamps tie and run backwards, and sequences leave gaps after a failed transaction, which look like a lost change (RFC 0002). Nor were positions from DynamoDB Streams' order, which is per shard and not dense, so it cannot serve as a cursor.
- **One change id, one position.** The check for a duplicate and the append are one atomic step.
- **An append and its effects are atomic.** A control change and the membership table change together or not at all. The deletion of a person-key record is not such an effect: the core requests it once the shred entry is appended and accepted (RFC 0008, "A shred is final when accepted").
- **A person-key put is conditional on the stored generation.** Each put names the generation of the stored record it replaces, none when no record of its person-key id is stored. The backend stores the request's records only if every one still replaces that generation, in one atomic step, and otherwise stores none and answers `Moved`. The core then reads the log and the records again, checks again and retries, up to the append's 64 tries before it answers `unavailable`. The condition is on the generation alone, because whether a record is acceptable depends on nothing else of the stored record: a re-wrap under the same generation stays acceptable whichever record of that generation is stored.
- **One space for an account the relay does not list.** The record that such an account created its one space ([What the relay checks](#what-the-relay-checks), "Who may create a space") is an effect of its genesis append, written only if the account has none yet; otherwise nothing of the append is applied, and the core refuses the genesis with `not_allowed`. Two devices of the account that push a genesis at once get one space between them (2026-11-13, #288).
- **Spaces within an admission.** The count of spaces an identity created under its admissions rises as an effect of its genesis append, which holds only while the count is below the admission's spaces; otherwise nothing of the append is applied, and the core refuses the genesis with `not_allowed`. Two devices of the account that push at once cannot exceed it (NOC-469).
- **Exact bytes.** A backend returns the frame byte for byte as it was appended.
- **Read your writes.** A read after a successful append sees the appended entries.
- **A new epoch after any loss.** A backend restored from a backup, or one that may have lost appends for any other reason, draws a new epoch before it serves a request.

One conformance test suite, run against every backend, holds these rules, so a new backend is interchangeable when it passes it. A backend that also serves the URLs of large changes itself, with `TokenUrls`, also passes that part of the suite, which tests uploads and downloads by token (NOC-303). How each backend keeps them:

| Rule                                  | SQLite                                                                                                                                                                       | Postgres                                                                                                                                                                                  | DynamoDB with S3                                                                                                                                                                                                                   |
| ------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Conditional append                    | One write transaction; the head is a row in `spaces`.                                                                                                                        | `UPDATE spaces SET head = head + n WHERE id = $1 AND head = $2`, then the inserts, in one transaction.                                                                                    | `TransactWriteItems`: a condition on the head item, plus the entry and change-id items (see [The AWS backend](#the-aws-backend)).                                                                                                  |
| One change id, one position           | A unique index on (space, change id).                                                                                                                                        | A unique index on (space, change id).                                                                                                                                                     | A change-id item per change, put with `attribute_not_exists`, in the same transaction.                                                                                                                                             |
| Conditional person-key put            | One write transaction that reads each stored generation before it writes.                                                                                                    | In one transaction, `UPDATE person_keys SET ... WHERE space = $1 AND id = $2 AND generation = $3`, or an insert where none is stored; a row count of zero rolls back and answers `Moved`. | `TransactWriteItems` with a condition expression on each item's generation in `person_keys`, or `attribute_not_exists` where none is stored.                                                                                       |
| One space per unlisted account        | A row of `guest_spaces`, keyed by the account's identity, inserted in the append's transaction after a check that none is there.                                             | The same table, with the identity as its primary key, inserted in the append's transaction.                                                                                               | An item of `spaces` under the account's 32-byte identity, put with `attribute_not_exists` in the append's transaction. (2026-11-13, #288)                                                                                          |
| Highest statement number per identity | A row of `statements`, raised with `MAX` in the append's transaction.                                                                                                        | The same table, raised with `GREATEST` in the append's transaction.                                                                                                                       | An item of `spaces` under the identity and the byte `s`, updated in the append's transaction on the condition that the stored number is lower; when that condition fails, the transaction goes again without the update. (NOC-420) |
| Admission per identity                | A row of `admissions`, keyed by the identity; `admit` upserts it and keeps `created`, and the append's transaction raises `created` after a check that it is below `spaces`. | The same table; the append raises `created` with `UPDATE ... WHERE created < spaces` in its transaction.                                                                                  | An item of `spaces` under the identity and the byte `a`; `admit` is an `UpdateItem` that keeps `created`, and the append raises it on the condition that it is below `spaces`. (NOC-469)                                           |
| Large frames                          | Kept inline.                                                                                                                                                                 | Kept inline.                                                                                                                                                                              | Frames above 8 KiB in S3, the entry points to them.                                                                                                                                                                                |
| Notifier                              | In process.                                                                                                                                                                  | In process, plus `LISTEN`/`NOTIFY` across relay processes.                                                                                                                                | API Gateway's connection API.                                                                                                                                                                                                      |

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
                       members, person keys,     uploads)
                       uploads, connections)
                          │
                          └──▶ API Gateway connection API: live entries to subscribers,
                               `added` to a member's connections
```

### Services

| Service                    | What it does                                                                                                                                               | Why this one                                                                                                   |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| API Gateway, WebSocket API | Terminates TLS and WebSockets, holds the connections, invokes Lambda for each message, and lets Lambda send to any connection.                             | No server to run, and nothing to pay while nobody is connected.                                                |
| Lambda                     | Runs the relay core, one invocation per incoming message. Rust on arm64, 256 MB.                                                                           | The same core as every other deployment; pays per message.                                                     |
| DynamoDB, on-demand        | Holds the log, the membership table, the person-key store, uploads, and the connection table.                                                              | Conditional transactions give dense positions and atomic effects; no capacity to plan; point-in-time recovery. |
| S3                         | Holds frames above 8 KiB and uploads.                                                                                                                      | Large items are cheaper there, and DynamoDB items stop at 400 KB.                                              |
| CloudWatch                 | Logs (ids, sizes, codes, times; no content and no keys; retention as in [What the relay sees](#what-the-relay-sees)), metrics, alarms, and a budget alarm. | Built in.                                                                                                      |

No VPC, no NAT gateway and no long-running server: all of these cost money while idle. AppSync, with GraphQL subscriptions, was not taken: a GraphQL schema around opaque bytes adds a layer with nothing to describe, and pricing per operation is no better. A long-running server on EC2 was not taken: it costs money while idle and needs patching; ECS Fargate is the long-running option if one is needed (see [What it costs](#what-it-costs)).

### Tables and keys

Every id is stored as bytes; positions are numbers. "PK" is the partition key, "SK" the sort key.

| Table         | PK            | SK            | Attributes                                                                                                  | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ------------- | ------------- | ------------- | ----------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `log`         | space id      | position      | change id, accepted at, author member id, kind, frame (inline) or S3 key and size                           | One item per change. A pull is one `Query` on the space from `position > after`, in order.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `changes`     | space id      | change id     | position                                                                                                    | Makes "one change id, one position" a condition inside the append transaction.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `spaces`      | space id      | —             | head, suite, created at, creator, quotas                                                                    | The head is the condition of every append. One reserved item holds the relay epoch: its key is the 5 bytes `epoch`, which no space id of 16 bytes can be (2026-11-12, #275). An account the relay does not list has one item under its 32-byte identity, with `guest_space`, the one space it created; neither a 16-byte space id nor the 5-byte `epoch` can be that key (2026-11-13, #288). The highest account key statement number the relay has seen for an identity is an item under the identity's 32 bytes and the byte `s`, with `statement` (NOC-420). An identity's admission is an item under the identity's 32 bytes and the byte `a`, with `until`, `spaces`, `admission_key` and `created` (NOC-469). A second reserved item, the 5 bytes `sweep`, holds where the orphan sweep stands: the last key a run visited, and when the last pass completed (2026-11-13, NOC-306; NOC-293). |
| `members`     | space id      | member id     | signing key, agreement key, certificate, grants with their from generations, revocations with their cutoffs | Written only by an append's effects. A global secondary index on member id, `by_member`, sorted by space id and carrying `current`, answers "which spaces is this member in" in id order and leaves out former members without reading the table (2026-11-12, #275). DynamoDB reads such an index only eventually consistent, so `welcome` may miss a membership an append has just written; the member learns it from `added` or on its next connection. The space's generation graph is one item per generation under the same space id.                                                                                                                                                                                                                                                                                                                                                         |
| `person_keys` | space id      | person-key id | generation, writer member id, wrapped record, signature                                                     | Written only after the core checked it against its person-key entry (RFC 0003, "The person key"; RFC 0008), in one `TransactWriteItems` with a condition expression on the generation it replaces; deleted only once the relay accepted its shred entry (RFC 0008, "A shred is final when accepted").                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `uploads`     | upload id     | —             | space id, member id, size, expires at, `ttl`                                                                | One item per upload a member began ([Large changes](#large-changes)), read consistently by the id a push names (2026-11-12, #275). Its frame goes straight to S3 through a presigned URL; a push takes it on the condition that its object holds exactly the declared size and that it is of that member and space. Each new upload deletes what expired, and the `ttl` attribute, in seconds, lets DynamoDB delete what no such sweep reached. There is no table of tokens: the URLs of large changes are presigned S3 URLs, so the AWS backend serves none of its own (2026-11-13, NOC-295; NOC-303).                                                                                                                                                                                                                                                                                            |
| `connections` | connection id | space id      | member id, connected at, expires at (TTL)                                                                   | One item per subscription, plus one for the connection itself. A global secondary index on space id finds a space's subscribers, and a global secondary index on member id finds a member's connections, to send `added`. TTL removes what a missed `$disconnect` leaves behind. An operator who keeps connection records keeps them after the connection ends, for the period it chose.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |

An append of n changes is one `TransactWriteItems` with 2n + 1 items, plus effects: the conditional update of the head in `spaces`, and for each change a put in `log` and a put in `changes`, each with `attribute_not_exists`. DynamoDB allows 100 items per transaction, so a push of 32 changes fits with room for effects. A transaction that fails on the head condition is retried by the core after re-reading the head; a transaction that fails on a change id tells the core which change is a duplicate.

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
- The bucket blocks all public access. S3's default server-side encryption is on, which protects nothing the frame's own encryption does not, but costs nothing.

All frames in S3 were not taken: an S3 PUT costs more than the DynamoDB write for a 1 KiB change, and every pull would need one GET per change. All frames in DynamoDB were not taken either: items stop at 400 KB, and a large frame costs two write units per KB in a transaction.

### Delivery to subscribers

After a successful append, the same Lambda invocation looks up the space's subscribers in `connections` and posts the new entries to each, through API Gateway's connection API. Delivery is best-effort: a post that fails is not retried. A member that misses an entry sees the gap at the next entry it receives, because entries carry dense positions and the head, and pulls the range. If no further entry comes, it catches up when it reconnects, which happens at the latest after 2 hours, when API Gateway closes every connection. Live delivery through DynamoDB Streams and a second Lambda was not taken.

When the append holds a control change that makes a member current in a space, the same invocation finds that member's connections through the global secondary index on member id in `connections` and posts `added` to each. It is as best-effort as live entries: a member that misses it learns of the space from `welcome` at its next reconnect, at the latest after 2 hours.

### Restores and the relay epoch

A restore from a backup, such as DynamoDB point-in-time recovery, brings back the relay as it was at the restore point. Every append after that point is gone from the relay, but not from the members. Without care, this breaks RFC 0002's dense positions:

- New appends would reuse the lost positions for different changes. A member whose cursor already passed those positions would skip the new changes and never notice.
- Members would not re-push their own lost changes, because those already carry a relay position.
- Person-key records that a later shred deleted would come back.

So a restore always ends with a **new relay epoch**, before the relay serves any request:

1. The operator restores the tables, and the restore procedure draws a new epoch. The relay refuses every request until it has done so.
2. The relay re-applies the effects of every accepted shred entry in the restored log, so no record survives that a shred in the restored log deleted.
3. Each member sees the new epoch in `welcome`, or gets `epoch_changed` on a `pull` or `subscribe`. It then treats every position it stored for this relay as unconfirmed, pulls each space from 0 and folds nothing new twice, because it recognises changes by their ids. Finally it pushes every change the relay lacks, in its local order: its own, and the ones it received from others. The relay gives each change a position in the new epoch.
4. Shred entries appended after the restore point come back in step 3, when the first member that holds one re-pushes it. Their effects delete the restored person-key records again.

**What it does not do.** Until a member that holds a lost shred entry reconnects, the relay serves the person-key record it deleted. The record is wrapped under a space key, so only members of the space can open it. A member could equally have kept the key, as RFC 0003 says for relay backups. A restore also costs every member a full pull of every space it belongs to: about the size of the log, once. The same procedure applies to any loss of appends, not only to a restore. Point-in-time recovery for 35 days brings back the membership table and the person-key store before any member reconnects. Its price: a shredded person-key record stays in the backups for up to 35 days, wrapped, as RFC 0003 states, and about 0.20 USD a month for a small team. No backups, with members repopulating a lost relay, was not taken. Restoring a backup under the same epoch was not taken: positions would be reused for different changes, and members past them would skip changes silently.

### What it does not do

- **No delivery guarantee faster than the next entry or the next reconnect.** A missed live entry is recovered then, not sooner, and a missed `added` at the next reconnect.
- **One region.** If the region fails, the relay is down, and members work in island mode until it is back (see [Island mode](#island-mode)). A second region would double the bill.
- **No relay-side compaction yet.** Without compaction, storage grows with every change. The compaction RFC will move old ranges to an archive.

## What it costs

These are rough monthly costs, from AWS's us-east-1 list prices as we know them in November 2026. eu-central-1 (Frankfurt) is about 10 to 20 percent more expensive. The numbers are not yet checked in the AWS pricing calculator for eu-central-1, so they are estimates, not quotes. Free tiers are left out.

Prices used: API Gateway WebSockets 1.00 USD per million messages (each up to 32 KB) and 0.25 USD per million connection minutes; Lambda on arm64 0.20 USD per million requests and 0.0000133 USD per GB-second; DynamoDB on demand 0.625 USD per million write request units and 0.125 USD per million read request units (a transactional write costs two units per KB), storage 0.25 USD per GB-month; S3 0.005 USD per thousand PUTs, 0.0004 USD per thousand GETs, 0.023 USD per GB-month; data transfer out 0.09 USD per GB after the first 100 GB; CloudWatch Logs 0.50 USD per GB.

One change of about 1 KiB, appended alone, costs 8 write units: 2 for the `log` item (frame and attributes are just over 1 KB), 1 for the `changes` item and 1 for the head update, doubled because it is a transaction. Batching several changes into one push shares the head update.

Telling a connected member that it was added changes neither table below by more than its rounding. The global secondary index on member id in `connections` adds one write unit to each connection item written: cents a month for a small team, and about 5 USD for 1,000 agents that reconnect 1 million times a month with three subscriptions each. An `added` message is one API Gateway message per open connection of the added member, as rare as members being added.

### A small team

Ten people with two devices each and ten agents, 30 members in 20 spaces of about 8 members each. Together they write 20,000 changes a day, 600,000 a month; each change reaches about 7 other members live.

| Item                           | Volume per month                                                                   | Cost (USD)                                               |
| ------------------------------ | ---------------------------------------------------------------------------------- | -------------------------------------------------------- |
| API Gateway messages           | 0.6 M pushes, 0.6 M answers, 4.2 M live entries, 0.5 M pulls, subscribes and pings | 5.90                                                     |
| API Gateway connection minutes | 30 members, 16 hours a day                                                         | 0.22                                                     |
| Lambda                         | 0.9 M invocations, about 50 ms each                                                | 0.30                                                     |
| DynamoDB writes                | 0.6 M changes × 8 units                                                            | 3.00                                                     |
| DynamoDB reads                 | membership and subscriber lookups, pulls: about 1.5 M units                        | 0.19                                                     |
| DynamoDB storage               | 0.8 GB more each month                                                             | 0.20 per month of history                                |
| S3                             | 1 % of changes above 8 KiB                                                         | 0.10                                                     |
| CloudWatch Logs                | about 1 GB                                                                         | 0.50                                                     |
| **Total**                      |                                                                                    | **about 10, rising to about 15 after a year of history** |

While nobody writes or connects, the relay costs only its storage: cents.

### 1,000 agents, each reading 1,000 times a minute

The reads are local, so the relay sees none of them: 1,000 × 1,000 reads a minute cost nothing on the relay (use case 4). The cost comes from what the agents write. We assume each agent writes **one change a minute** on average, around the clock, in spaces of about 10 members, all connected, so each change reaches 9 other members live. That is 43.2 million changes a month.

| Item                           | Volume per month                                                  | Cost (USD)                                                       |
| ------------------------------ | ----------------------------------------------------------------- | ---------------------------------------------------------------- |
| API Gateway messages           | 43.2 M pushes, 43.2 M answers, 389 M live entries, 1 M reconnects | 476                                                              |
| API Gateway connection minutes | 1,000 agents, always connected: 43.2 M                            | 11                                                               |
| Lambda                         | 44 M invocations, about 100 ms each with the fan-out              | 23                                                               |
| DynamoDB writes                | 43.2 M changes × 8 units                                          | 216                                                              |
| DynamoDB reads                 | about 86 M units                                                  | 11                                                               |
| DynamoDB storage               | 56 GB more each month                                             | 14 per month of history                                          |
| S3                             | 1 % of changes above 8 KiB                                        | 4                                                                |
| Data transfer out              | about 390 GB of live entries                                      | 27                                                               |
| CloudWatch Logs                | about 20 GB                                                       | 10                                                               |
| **Total**                      |                                                                   | **about 800, rising by about 14 for each month of history kept** |

The cost grows linearly with writes times the members each write reaches. At ten writes per agent per minute it is about ten times as much, around 8,000 USD a month. Live delivery through API Gateway is more than half of it. For comparison, a central database answering the same 1,000 × 1,000 reads a minute through API Gateway alone would pay about 43,000 USD a month for the 43 billion requests, before the database.

At this scale, a long-running WebSocket server on ECS Fargate behind a load balancer, with the same relay core and the same DynamoDB tables, pays no per-message price: roughly 60 USD for two tasks, 25 USD for the load balancer, plus the same DynamoDB, storage and transfer, about 370 USD in total. It costs about 45 USD a month even when idle, so it loses for a small team. Because the relay core is the same, switching is a deployment change, not a redesign. API Gateway and Lambda were chosen: about 10 USD a month for a small team and nothing while idle. The Fargate server was not taken for now: at least 45 USD a month, and about 370 USD in the 1,000-agent case.

## Island mode

**When the relay is unreachable**, nothing changes for reads and writes:

- Reads never touched the relay; they come from the local view.
- A write enters the member's local log at once, folded, with no relay position (RFC 0002). The SDK reports how many of the member's changes the relay has not confirmed yet.
- The member retries the connection with exponential backoff and jitter, up to a few minutes between attempts.
- Members that can reach each other directly, on one network, exchange changes with the same messages as with the relay: `push`, and `pull` or `subscribe` with the other member's own local positions as the cursor. A member that answers runs the same checks as the relay, plus decryption. How members find each other on one network is a later RFC.
- Membership changes and key rotations made on an island are control changes like any other. RFC 0003 says what happens when two islands rotate at the same time.

**On reconnect**, a member:

1. Authenticates and, for every space, **pulls** from its last confirmed cursor up to the head (from 0, if the relay epoch changed), folding as it goes. It recognises changes it already holds, for example from another member directly, by their ids.
2. **Pushes** every change in its log that has no relay position yet, in the order of its local log, in pushes of at most 32: its own changes and the ones it received directly from other members. Changes the relay already holds come back as `duplicate`, with their position.
3. Records the relay position of every change, and **subscribes** from its new cursor.

Pulling first lets the member fold a membership entry that removed it, which the relay's `not_member` carries, before it pushes, and spares the relay the uploads it already holds. Order on the relay does not matter for the result: every member folds the same set of changes to the same state, in any order (principle 2).

**What island mode does not do.**

- Changes made on an island reach the members on other islands only when a path exists again, through the relay or directly between members.
- The relay refuses a revoked author's changes above the revocation's cutoff, also when they were written on an island before the revocation (see [What the relay checks](#what-the-relay-checks)). Members reject them too, so the verdict is the same everywhere; the change stays in the logs of the members that hold it, and the SDK reports it ([RFC 0008, "The cutoff"](0008-membership.md#the-cutoff)).
- Nothing enforces one global truth at write time, on an island or off it (RFC 0001).
- A relay that comes back after losing data, restored from a backup or empty, draws a new relay epoch, and its members repopulate it by their pushes (see [Restores and the relay epoch](#restores-and-the-relay-epoch)). Members match changes by id (RFC 0002). How a space moves between relays on purpose is a later RFC.

## What this RFC needs from RFC 0002, RFC 0003 and RFC 0008

| Need                                                                                                                                                                         | From                                                           | Status                                                                |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | --------------------------------------------------------------------- |
| The relay can compute a change id, the author, the key generation, the kind and the suite from the frame alone.                                                              | RFC 0002                                                       | Met by its header and change ids.                                     |
| Control bodies (membership entries, key envelopes, key chain entries, shred entries) are readable by the relay and carry the public keys and certificate of an added member. | RFC 0002, RFC 0003                                             | Met: RFC 0003, "Sharing a space key with a new member", step 1 and 3. |
| A key envelope names the member id it is for and its generation, readable by the relay, so that `keys` can return a member's own envelopes.                                  | RFC 0003                                                       | Met: RFC 0003 lists both as clear metadata.                           |
| The first change of a space is a control change that names the creator as its first member, with its public keys, so the relay can accept a new space.                       | [RFC 0008](0008-membership.md#the-first-change-of-a-space)     | Met: the genesis.                                                     |
| The membership rules the relay applies, the person-key entry, the cutoff and when an irreversible effect may happen.                                                         | [RFC 0008](0008-membership.md#how-the-relay-applies-the-rules) | Met.                                                                  |
| The member's signing key signs the relay challenge, with its own context string.                                                                                             | RFC 0003                                                       | Met: RFC 0003, "The member key".                                      |
| Person-key entries with a commitment, signed person-key records, and shred entries with a second account's sign-off that the relay can verify.                               | RFC 0003                                                       | Met: RFC 0003, "The person key".                                      |
| Person-key records carry their person-key id, generation and writer member id outside the wrapping.                                                                          | RFC 0003                                                       | Met: RFC 0003, "The person key".                                      |

## Agreement with GENESIS.md and RFC 0001

This RFC agrees with GENESIS.md and RFC 0001. It makes them, and RFC 0002, more precise in these points, each stated where the other text says it:

- **The relay sees more than RFC 0002's list.** [What the relay sees](#what-the-relay-sees) adds what the protocol shows (when each member is online, its client, its cursors, upload sizes), the person-key records, what the membership rules show, and what the server sees, with the AWS setting each item depends on; it keeps what the relay learns apart from what the server sees. RFC 0002's list, [What the relay can see, and what it cannot](0002-change-and-log-format.md#what-the-relay-can-see-and-what-it-cannot), links this one, and RFC 0001, GENESIS.md, use case 2 and the FAQ link both.
- **Use case 4, "at no cost".** The reads are free; the writes are not ([What it costs](#what-it-costs)). Use case 4 says "reads at no cost" and what the writes cost.
- **Use case 5, members on the same network.** This RFC defines the messages members exchange directly, but not how they find each other. Use case 5 says that is missing until that later RFC exists.
- **Who uploads.** The uploader must be an authenticated current member of the space; the author may still be any member. This narrows RFC 0002 without contradicting it, and RFC 0002 states it in ["On the relay"](0002-change-and-log-format.md#on-the-relay).

## Summary of the choices

| Question                                     | This RFC's answer                                                                                                                                                                                                                                                                  |
| -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| How does a member talk to the relay?         | One WebSocket connection, CBOR messages, authenticated by a challenge signed with its member key.                                                                                                                                                                                  |
| What can it do?                              | Push changes, pull from a cursor, subscribe to a space, fetch its key envelopes, read and write the person-key store.                                                                                                                                                              |
| What does the relay check?                   | Canonical frames, signatures, membership of author and uploader, membership rules, duplicates. All with public data.                                                                                                                                                               |
| What does it see?                            | Membership, who writes when and how much, who is online from where, who follows what, how many persons a space holds keys for. The server on AWS sees more, as its settings allow. No content.                                                                                     |
| How do backends stay interchangeable?        | All checks in one core; backends implement one storage interface and pass one conformance suite.                                                                                                                                                                                   |
| How does it run on AWS?                      | API Gateway WebSockets, Lambda, DynamoDB on demand, S3 for frames above 8 KiB, in eu-central-1.                                                                                                                                                                                    |
| What does it cost?                           | About 10 USD a month for a small team; about 800 USD for 1,000 agents writing once a minute; nothing for local reads.                                                                                                                                                              |
| What if the relay is down?                   | Members keep working; on reconnect they pull, then push what the relay has not confirmed.                                                                                                                                                                                          |
| What if the relay is restored from a backup? | It draws a new epoch; members reset their cursors, pull and push what it lacks, and lost shreds are re-applied.                                                                                                                                                                    |
| Who may change the person-key store?         | A current member, with a signed record for a person key the log names (RFC 0003, "The person key"); only a signed-off shred entry deletes one, or, for a provisional shred, the erasure decision that finalizes it, which the relay accepts no sooner than 7 days after the shred. |

## How this RFC relates to the others

It builds on [RFC 0001](0001-nocentraldb.md), above all [the design in one page](0001-nocentraldb.md#the-design-in-one-page), on the principles in [GENESIS.md](../../factory/GENESIS.md), and on [use cases](../use-cases.md) 2, 4, 5 and 7. It uses the change, the log and the cursor of [RFC 0002](0002-change-and-log-format.md) (NOC-6, decided) and the keys, membership entries, key envelopes and person-key store of [RFC 0003](0003-keys-and-cryptography.md) (NOC-7, decided), and the genesis, roles, cutoffs and person-key entry of [RFC 0008](0008-membership.md) (NOC-23, decided), without redefining them. Where this RFC needs something from either, it says so in [What this RFC needs from RFC 0002, RFC 0003 and RFC 0008](#what-this-rfc-needs-from-rfc-0002-rfc-0003-and-rfc-0008).

## Decisions

- **2026-11-11 · The relay refuses an erasure decision that comes too early.** (NOC-230)
- **2026-11-12 · The AWS backend's tables and keys.** ([decision](../../factory/decisions/2026-11-12-NOC-270-the-aws-backend-keeps-uploads-in-a-table-of-its.md); [decision](../../factory/decisions/2026-11-12-NOC-270-s3-keys-and-the-epoch-item-name-ids-in-lowercase-hex.md))
- **2026-11-12 · An account the relay does not list may create one space, its account space.** ([decision](../../factory/decisions/2026-11-12-NOC-283-a-guest-accounts-one-space-is-an-effect-of-its-genesis-append.md))
- **2026-11-12 · The member index is read eventually consistent.** ([decision](../../factory/decisions/2026-11-12-NOC-270-members-of-reads-the-member-index-eventually-consistent.md))
- **2026-11-13 · A guest account's one space is an effect of its genesis append.** ([decision](../../factory/decisions/2026-11-12-NOC-283-a-guest-accounts-one-space-is-an-effect-of-its-genesis-append.md))
- **2026-11-13 · Token URLs are a second backend trait, and the AWS backend keeps no tokens.** ([decision](../../factory/decisions/2026-11-13-NOC-303-token-urls-are-a-second-backend-trait-and-the-aws-backend-keeps-no-tokens-table.md))
- **2026-11-13 · The orphan sweep keeps where it stands in a reserved item.** ([decision](../../factory/decisions/2026-11-13-NOC-293-the-orphan-sweep-runs-hourly-in-bounded-runs-that-resume-from-a-cursor.md))
- **2026-11-15 · Every message travels as base64 in one WebSocket text frame.** ([decision](../../factory/decisions/2026-11-15-NOC-338-every-message-travels-as-base64-in-one-text-frame-of-at-most-32-kb.md))
- **2026-11-20 · The relay hands a removed member the control change that removes it.** ([decision](../../factory/decisions/2026-11-20-NOC-383-the-relay-hands-a-removed-member-the-control-change-that-removes-it.md); [decision](../../factory/decisions/2026-11-20-NOC-383-the-error-that-ends-a-removed-member-s-read-carries-its-removal-at-key-5.md))
- **2026-11-22 · The relay admits by the account's identity, the recovery key, with the account key for an account without one.** ([decision](../../factory/decisions/2026-11-22-NOC-413-the-relay-admits-by-the-account-s-identity-the-recovery-key.md))
- **2026-11-23 · A later admission replaces the earlier one and keeps its count of spaces created, and an older admission that has not lapsed can be presented again.** (NOC-493)
- **2026-11-23 · `admit` carries an admission's bytes, its refusals are `malformed` and `not_allowed`, and a genesis goes through the allowlist, then an admission, then the guest's one space.** ([decision](../../factory/decisions/2026-11-23-NOC-469-admit-carries-an-admission-s-bytes-and-is-refused-with-malformed-or-not-allowed.md))
- **2026-11-23 · A change at the 16 MiB limit fits in 256 MiB of core memory, natively and in a browser tab's WebAssembly memory; a phone was not measured.** ([decision](../../factory/decisions/2026-11-23-NOC-479-a-change-at-the-16-mib-limit-fits-in-256-mib-of-core-memory.md))
- **2026-11-23 · The SDK splits a write above the largest frame between objects, and refuses one object above it.** ([decision](../../factory/decisions/2026-11-23-NOC-421-a-write-above-the-relay-change-limit-is-split-between-objects.md))
- **2026-11-27 · A self-hosted `ncdb-relay` takes its admission keys with `--admission-key`, once per key.** ([decision](../../factory/decisions/2026-11-27-NOC-500-a-self-hosted-ncdb-relay-takes-admission-keys-with-admission-key.md))

## History

- 2026-11-10 · First published (RFC 0001 to RFC 0010 rewritten as fresh texts, NOC-165)
- 2026-11-11 · RFC 0008 makes a shred final when accepted, and widens the sign-off for one admin account (NOC-229, #220)
- 2026-11-12 · RFC 0008 gains the account key statement entry and the provisional erasure (NOC-187, NOC-230, #227)
- 2026-11-12 · The Rust SDK syncs from the browser over its WebSocket and fetch(), and the relay's large-change URLs answer CORS (NOC-175, #251)
- 2026-11-12 · RFC 0007 records the AWS backend's tables and keys as decided on #275 (NOC-270, #278)
- 2026-11-12 · A leave whose answer was lost is confirmed, not left unconfirmed forever (NOC-276, #285)
- 2026-11-12 · RFC 0007 lets a guest account create one space, its account space (NOC-283, NOC-286, #286)
- 2026-11-13 · The relay lets an account it does not list create one space, its account space (NOC-283, #288)
- 2026-11-13 · The AWS backend keeps no tokens table; token URLs are a trait of backends that serve them (NOC-303, #312)
- 2026-11-13 · The relay's orphan sweep runs hourly in bounded runs that resume where the last stopped (NOC-293, #315)
- 2026-11-16 · Every message travels as base64 in one text frame, at most 23 KiB, so the AWS relay accepts it (NOC-338, #354)
- 2026-11-19 · The RFC follows the glossary's terms, says under its status what 0.1 builds, and states no stale fact about the code (NOC-362, #387)
- 2026-11-19 · Decisions and History record the decisions and changes since the RFC's publication (NOC-362, #388)
- 2026-11-19 · The member index is read eventually consistent (NOC-362, #389)
- 2026-11-20 · Its dependencies moved to the end, content unchanged, at the owner's request (NOC-362, #387)
- 2026-11-20 · The error that ends a removed member's pull or subscription carries the control change that removes it, so its own copy folds the removal (NOC-383)
- 2026-11-22 · The relay admits an account by its identity, keys the guest's one space by it, and refuses a genesis whose statement a newer one superseded, as RFC 0015 decides (NOC-420, #453)
- 2026-11-23 · Its status line and its Decisions entries name nobody who decided; the decision log records it (NOC-454, #449)
- 2026-11-23 · The relay takes admission tokens with `admit`, and an admitted account creates spaces up to its admission's spaces (NOC-469)
- 2026-11-23 · Inline attributions keep the date and the ticket and name nobody who decided; the decision log records it (NOC-481, #475)
- 2026-11-23 · Large changes states the memory budget of a change at the 16 MiB limit, 256 MiB, which a release-only guard test holds (NOC-479)
- 2026-11-23 · The SDK splits a write above the largest frame between objects and refuses one object above it, so its own writes no longer meet `too_large` (NOC-421, #468)
- 2026-11-27 · Admit names `--admission-key`, with which a self-hosted `ncdb-relay` takes its admission keys (NOC-500)
