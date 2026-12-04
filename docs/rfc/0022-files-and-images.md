# RFC 0022: Files and images, as a field type and as embeds in rich text

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-537 · Draft

This RFC gives NoCentralDB a place for files and images. An app that imports notes with images, or keeps a scan of a contract next to a customer, has nowhere to put the bytes today: no field type holds a file, and [RFC 0013](0013-rich-text.md) leaves images in rich text out of scope until there is a blob store. The RFC says how a file is sealed, stored at the relay, synced to every member and read; how a field and a rich-text embed refer to it, and what a member sees before the bytes arrive; what deleting an object, deleting a file and erasing a person do to it; and what it costs at the relay.

It builds on the relay of [RFC 0007](0007-relay.md), whose large changes already travel through S3, and on the keys of [RFC 0003](0003-keys-and-cryptography.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0022 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Draft, for the owner to decide. It adds a sealed format, messages and errors to the relay protocol, two control entry types, a field type and public names to both SDKs, and storage and cost at the relay, which GENESIS.md reserves for the owner. The owner scheduled the draft on 2026-12-04; building waits for the decided RFC and the owner's slot, after hardening. Every choice names its options and a recommendation; [Questions for the owner](#questions-for-the-owner) lists them, Q1 to Q17. The text below describes the recommended answers.

**At 0.1.** Not built. No release has a field for files, and rich text has no embeds; the [follow-up tickets](#follow-up-tickets) build them once the owner decides.

**Out of scope.** Thumbnails and previews that the core computes. Streaming a file while it is written, which is the stream field type's (`nc.stream`, reserved). Exchanging files directly between members in island mode, which waits for the RFC on finding members (RFC 0007). Deleting a whole space, which the draft RFC 0014 designs. Compaction, which the compaction RFC (NOC-546) designs. How an agent's MCP tools hand a file to a model ([RFC 0017](0017-mcp-server.md)).

## Summary

| Question | Answer |
| --- | --- |
| What is a file? | Bytes that an app writes once and never edits, with a name and a media type. A new version is a new file. |
| How is it sealed? | Under a key of its own, 32 random bytes drawn for that file, in chunks of 64 KiB, each sealed with XChaCha20-Poly1305 (Q2, Q3). The file is padded first, so its size tells the relay little (Q4). Its id is the SHA-256 hash of the sealed bytes. |
| Where does the key live? | In the field's value, inside the change's sealed payload, as every value does. The relay never holds it. |
| Where do the bytes live? | In the space's file store at the relay, beside the log, not in it (Q1); on AWS, in S3. On each member, sealed, beside its database. |
| How large may it be? | 100 MiB (Q5). |
| Who fetches it? | Every member of the space, in the background, as it keeps the full log (Q6). A device may choose to fetch only what the app opens. |
| How does a field refer to it? | `nc.file()`, type `ncdb/file`: a basic value whose value is the file's reference: its id, its key, its size, its media type and its name (Q7). It can be personal. |
| How does rich text show it? | An embed node that names an object with a file field, the way a mention names a person's object, and reads as `![alt](ncdb:<space id>/<object id>/<field>)` in Markdown (Q8). |
| What does a member see before the bytes arrive? | The name, media type and size at once, from its view, and the file's state: `here`, `fetching`, `waiting`, `deleted`, `erased` or `damaged`. A read never waits for the network. |
| What does deleting the object do? | Nothing to the file. The object can be restored, so its file stays, as deleted content stays in history. |
| How is a file deleted? | By a **file deletion**, a control change signed off like an erasure (Q9). Members and the relay delete the bytes once they accept it. |
| What does an erasure do? | A personal file's reference is sealed under the person key, so the shred makes it unreadable at once; members and the relay then delete its bytes (Q10). |
| What does it cost? | On AWS, 0.023 USD per GB-month stored, and about 0.09 USD per GB for every member that fetches it. Each identity has a quota of stored bytes for the spaces it created (Q11). |
| What does the relay see? | Each file's id, padded size, uploader and upload time, which member fetched it when, and which files were deleted. Never a name, a media type, a key or the bytes. |

## The problem

The first consumer imports notes whose images sit in S3 today. NoCentralDB has no place for them, so the import writes a placeholder with a description where an image was (NOC-537). Four things keep a file from being one more value:

- **A change is not the place for megabytes.** The relay accepts no change above 16 MiB ([RFC 0007, "Large changes"](0007-relay.md#large-changes)), and every member downloads every change of its spaces when it joins. A file in the log would sit there for good: the log is append-only, and positions are dense ([RFC 0002](0002-change-and-log-format.md)).
- **The relay must not read it.** A photo of a person is often the most sensitive part of a record.
- **A member may not hold the bytes yet.** A change that names a file can arrive before the file does, on a phone, a browser tab or an agent that has just joined. GENESIS keeps the network off the read path, so a read must answer without waiting.
- **Files are large, and storage and transfer cost money.** A team that shares a gigabyte of images pays for every member that downloads it.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| File | Bytes an app writes once, with a name and a media type. It is never edited; a changed file is a new file. |
| File key | 32 random bytes drawn for one file, which seal it. |
| Sealed file | The file, padded and sealed under its file key, in chunks: the bytes the relay stores and members exchange. |
| File id | The SHA-256 hash of the sealed file, 32 bytes. It names the file in a space's file store. |
| Reference | The value of a file field: the file id, the file key, the size, the media type and the name. It travels inside the sealed payload of a change. |
| File store | The files of one space, at the relay and on each member, keyed by file id. It sits beside the log, not in it. |
| File deletion | A control change that deletes files from a space's file store, signed off like an erasure. |

## How a file is sealed

The writing member seals the file before anything leaves its device:

1. It draws a **file key**, 32 random bytes from the operating system, as it draws a person key ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).
2. It pads the file ([Padding](#padding)).
3. It cuts the padded file into chunks of 64 KiB, the last one shorter, and seals each chunk on its own ([Format of a sealed file](#format-of-a-sealed-file)).
4. It hashes the sealed bytes with SHA-256. The hash is the **file id**.

A key of its own for each file, carried in the reference, keeps the file apart from the space key's generations: rotating the space key does not touch it, and a file that moves to another space is sealed again there under a new key ([Moving and copying an object](#moving-and-copying-an-object)). A member removed from a space keeps the keys of the files whose references it received, as it keeps every change it received ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)). Matrix seals attachments the same way: a fresh key per file, sent inside the encrypted event, with a SHA-256 hash of the ciphertext beside it ([Matrix, "Sending encrypted attachments"](https://spec.matrix.org/latest/client-server-api/#sending-encrypted-attachments)).

**Options not taken (Q2).** A subkey of the space key, derived from the generation and the file id: no key in the reference, but a file that moves or is copied must be sealed again anyway, and an erasure could not reach a personal file, since the person key would seal its reference but not its bytes. Convergent encryption, a key derived from the file's own bytes, would let the relay store a file once for every member that writes it, but it shows the relay that two spaces hold the same file and lets anyone who has a file check whether a space holds it.

**Chunks (Q3).** A file is sealed in chunks so that no member, the browser included, needs the whole file in memory to seal, check or open it, and so that a member can check a download as it arrives. The chunk size, 64 KiB, is age's ([age, "Payload"](https://github.com/C2SP/C2SP/blob/main/age.md#payload)): its 40 bytes of nonce and tag per chunk add 0.06 %. Each chunk's associated data names its index and whether it is the last, so chunks can neither be reordered nor cut off; this is the STREAM construction of Hoang, Reyhanitabar, Rogaway and Vizár (CRYPTO 2015), which age also follows. The chunks take a random nonce each, as everything a space key seals does, so the layout needs no counter. Two options were not taken: libsodium's `secretstream`, which does the same, but would add libsodium, or a port of it, beside the RustCrypto crates the core already uses; and one AEAD over the whole file, which needs the whole file in memory, 100 MiB of a browser tab's WebAssembly memory of 256 MiB.

### Padding

The size of a sealed file is the one thing about it the relay learns without a key, and a size can name a well-known file. The writer pads the file with zero bytes to the length the **Padmé** rule gives (Nikitin et al., "Reducing Metadata Leakage from Encrypted Files and Communication with PURBs", PETS 2019): it keeps the top bits of the length, about the logarithm of the logarithm of it, and rounds the rest up, so the padding is at most 12 % and, for large files, far less. The reference carries the true size, so a reader cuts the padding off. Padding to a multiple of 64 KiB was not taken: a photo of 3 MB would still show its size to within 2 %. No padding was not taken either (Q4).

### Format of a sealed file

```text
sealed file  = header || chunk 0 || chunk 1 || ... || chunk n-1
header       = "nocentraldb/file" (16 bytes, ASCII) || format version (1 byte, 1) ||
               suite id (8 bytes, big-endian)                                      25 bytes
chunk i      = nonce (24 bytes) || ciphertext || tag (16 bytes)
chunk subkey = HKDF-SHA256(ikm = the file key, salt = none, info = "nocentraldb/file-chunk")
associated data of chunk i = "nocentraldb/file-chunk" || header (25 bytes) ||
                             chunk index i (8 bytes, big-endian) || last (1 byte: 1 for chunk n-1, else 0)
plaintext of chunk i       = bytes 65,536 × i up to 65,536 × (i + 1) of the padded file
  AEAD                     = XChaCha20-Poly1305, random nonce
file id      = SHA-256(sealed file)
```

- **Every chunk but the last holds 64 KiB.** The last holds the rest, 1 to 65,536 bytes; an empty file is one empty last chunk. A sealed file whose chunks do not follow this is damaged.
- **The hash input starts with a context string,** `"nocentraldb/file"`, as every hash input of RFC 0003 does, here as the start of the header, so the file id needs no prefix of its own and the relay can compare it with the hash S3 computes over the stored bytes ([At the relay](#at-the-relay)).
- **The subkey** follows RFC 0003: no key serves two purposes, and the label is not a prefix of another label. The file key seals nothing else.
- **The suite** is RFC 0002's suite id, so a later suite can change the primitives without a new format version.

The core opens a chunk only after its tag verifies, and reports a file whose hash, chunks or tags fail as `damaged`, naming the member whose change carried the reference.

## How a field refers to a file

`nc.file()` declares a file field, of type `ncdb/file`, rule 1. It is a basic value: the last writer wins, and a write that loses stays readable as a conflict ([RFC 0004, "Basic values"](0004-merge-rules-basic-types.md#basic-values)). A field holds one file. A list of attachments is a collection of objects, each with a file field and a link to its parent, which the app already declares the way it declares any child object; a set of references, `nc.files()`, was not taken for v1 (Q7). Neither was a separate `nc.image()`: an image is a file whose media type says so.

The value of a set on a file field is the reference, a CBOR map in RFC 0002's profile:

```text
reference (CBOR map, argument 1 of a set)
├── 1 file id       32 bytes
├── 2 file key      32 bytes
├── 3 size          uint: the file's length in bytes, before padding
├── 4 media type    text, such as "image/jpeg"; "application/octet-stream" when the app gives none
└── 5 name          text, optional: the file's name as the app gives it, such as "receipt.pdf"
```

Keys 6 to 63 are "must understand" and keys from 64 up "may ignore", as in RFC 0004's arguments. Clearing the field writes `null`.

- **It can be personal.** `nc.file().personal({ person })` seals the reference under the person key, as [RFC 0003, "Personal value"](0003-keys-and-cryptography.md#personal-value) seals any basic value: the sealed value's plaintext is the reference's canonical CBOR. A scan of a passport or a profile photo is then erased with the person ([Erasure](#erasure)). This widens [RFC 0005, "What the build checks"](0005-schema-and-model-lock.md#what-the-build-checks), which allows only the basic values `nc.string`, `nc.int`, `nc.float`, `nc.boolean` and `nc.oneOf` to be personal, by one more basic value.
- **It cannot be indexed** in v1. An index on a file's name or size can come later.
- **It reads as plain data.** `space.get` gives `{ id, name, type, size }`: the file id as 64 lowercase hex digits, the name, the media type and the size. The file key never reaches the app ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)).

## How rich text shows a file

An image in a rich-text document is an **embed**: an inline node named `ncFile` with the attributes `space`, `id` and `field`, which name an object and its file field, and `alt`, the image's text for a reader who cannot see it. It holds no reference and no key. The editor shows the file by reading the object's file field from the member's copy, as a mention shows a person's name ([RFC 0013, "Mentions"](0013-rich-text.md#mentions)); the SDK's TipTap extension `NcFile` does that and shows a placeholder of the file's state while it is not `here`. Pasting or dropping a file into the editor calls the app's `place` function, which creates the object in the collection the app chose and returns it, so the app decides where the file lives and who can see it.

In Markdown an embed reads `![alt](ncdb:<space id>/<object id>/<field>)`, beside the mention's `[@](ncdb:<space id>/<object id>)` ([RFC 0013, "Reading"](0013-rich-text.md#reading)). `nc.richText.fromMarkdown` accepts that form of image, and only that form; an image with any other URL stays refused with `invalidValue`, as [RFC 0013, "The first content"](0013-rich-text.md#the-first-content) refuses every image today. An import writes each image's object first, then the document that embeds it.

An embed that names an object, not a file, keeps each mechanism in one place: the file's key, its erasure and its deletion belong to the file field, and the document only points to it. A node that carries the reference itself was not taken (Q8): the file key would sit in the Yjs document, in its Markdown, which agents read and may log, and in every update of its history, and deleting the image from the document would never let the file go, since deleted text stays in the log ([RFC 0013, "Deleted text stays in the log"](0013-rich-text.md#deleted-text-stays-in-the-log)).

## Storing and fetching

### At the relay

The relay keeps a **file store** for each space, beside the log. A file is not a change: it has no position, no author sequence and no place in any member's fold. Only the reference, inside a change, says which object holds it. A file in the log, as a run of changes of up to 16 MiB each, was not taken (Q1): it could never be deleted, and every member that joins would download every file before it could read the space. Files kept outside NoCentralDB, in the app's own storage with the key in a field, were not taken either: the developer would handle keys, storage and their deletion.

Three requests join [RFC 0007's protocol](0007-relay.md#the-protocol), each a message of its own on the member's connection:

```text
member → relay   file-upload   {req, space, id, size}
relay  → member  file-upload   {req, url}  or  {req, stored: true}
member → (url)   PUT the sealed file
member → relay   file-commit   {req, space, id}
relay  → member  file-commit   {req}
member → relay   file-fetch    {req, space, id}
relay  → member  file-fetch    {req, url, size}
```

- **`file-upload`** needs a writer of the space, by the relay's membership table, as a push does. The relay answers with a presigned PUT URL valid for 15 minutes that fixes the size and the SHA-256 checksum, the file id, so S3 itself refuses other bytes, or with `stored: true` when the space's store holds the file already.
- **`file-commit`** reads the stored object's size and checksum, compares them with the id and the size, and records the file: its id, size, uploader and time. A file is in the store only once committed. Committing again is no error.
- **`file-fetch`** needs a current member of the space, any role. It answers a presigned GET URL valid for 5 minutes, and the member checks the hash and every chunk as it reads.
- **The largest sealed file** the relay accepts is the sealed size of a file of 100 MiB, 104,857,600 bytes, padded (Q5). That fits one presigned PUT, which S3 takes up to 5 GB, and a phone's download, and leaves room for scans, recordings and short videos. 16 MiB, the change limit, was not taken: a scanned contract or a minute of video exceeds it. 1 GiB with multipart uploads was not taken: S3's checksum of a multipart upload is not the hash of the whole, so the relay would have to read the bytes.

New errors join [RFC 0007, "The errors"](0007-relay.md#the-errors): `file_missing` (the store holds no committed file under that id), `file_deleted` (a file deletion removed it), `file_too_large`, `file_mismatch` (the stored bytes do not match the id or the size) and `file_quota` ([Cost and quota](#cost-and-quota)).

**On AWS**, a sealed file sits in the bucket of RFC 0007 under `files/<space id>/<file id>`, uploaded through `uploads/` as a large change is ([RFC 0007, "How large changes go to S3"](0007-relay.md#how-large-changes-go-to-s3)). A table `files`, keyed by space id and file id, holds the size, the uploader and the time, and the `spaces` item counts the space's stored bytes in the same transaction. The bucket's CORS rule covers `files/` as it covers `frames/`, so a browser fetches with `fetch()`. The relay never reads a file's bytes: S3 checks the checksum on upload, and `file-commit` reads it back with the object's metadata. Reading every upload in Lambda to hash it was not taken: a file of 100 MiB takes seconds of a function's time and memory (Q13).

### On a member

A member keeps the sealed files of its spaces beside its database: in a directory natively, in the browser's private file system (OPFS) in the browser ([RFC 0006, "The browser"](0006-local-view.md#the-browser)). It keeps them sealed and opens them on read, so a file it deletes is ciphertext wherever a copy of the disk survives, and a personal file whose person key is shredded cannot be opened from a stale copy.

- **Writing.** `space.files.add(bytes, { name, type })` seals the file into the member's store and returns a file to set in a `write`. The SDK uploads a file before it pushes the first change that names it, so a member that receives the change can fetch the file at once. A file that no write sets is never uploaded and is deleted when the database closes. A file above 100 MiB is refused with `fileTooLarge` before anything is written.
- **Without a relay.** `space.files.add` and the `write` that sets the file need no relay, as no `write` does. On the writing device the file reads `here` at once, and an embed that names its object shows it, before the relay has ever seen it. The SDK uploads the file once the relay is reachable, before it pushes the changes that name it. An import on a device that is offline therefore writes its notes, their images and the embeds whole, and syncs them later; other members can fetch each image as soon as the note that embeds it arrives, since each file is committed before the change that names it is pushed, unless the relay refuses its upload (see "Pushing when a file waits" below). Until its download completes, the image reads `fetching`.
- **Many files at once.** `space.files.add` seals one file and can run for many files at the same time. One `write` may set any number of them: a reference takes about 100 bytes of the change, so a `write` of a thousand images stays far below the change limit, and a larger one is split between objects as every `write` is ([RFC 0009, "One write, one change"](0009-sdk-api.md#one-write-one-change)). The SDK uploads the files of a push in parallel, a few at a time, each through its own `file-upload` and `file-commit`. A call that seals a list of files, and relay requests that take a list, were not taken (Q15): they would save the app a loop and the relay a few messages per file, which neither the cost nor the time of an import notices.
- **Fetching.** By default, a member fetches every file of its spaces in the background, as it keeps the whole log ([RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page)): a file is then readable in island mode, like the rest of the space. A database opened with `files: "onDemand"` fetches a file only when the app first opens it, for a phone or a browser tab short of storage (Q6). Fetching only on demand by default was not taken: a member would hold a space it could not read offline, and the relay would learn when each member looks at which file.
- **Pushing when a file waits.** When the relay refuses an upload, with `file_quota` for example, the SDK pushes the change anyway, since a member's changes are pushed in order and a held change would hold every later one. The SDK keeps the sealed file, reports the refusal in the space's status, and uploads it again once the relay accepts. Other members see the file as `waiting` until then.

### What a member sees before the bytes arrive

The reference is in the member's view as soon as the change that carries it is folded, so the name, the media type and the size read at once. The bytes read through `space.files.open(file)`, which answers at once, from the member's copy, with the file's **state**:

| State | Meaning | What the app shows |
| --- | --- | --- |
| `here` | The member holds the sealed file and it verified. `bytes()`, `blob()` and `stream()` open it. | The file. |
| `fetching` | The relay holds it and the member is downloading it, with the bytes so far. | A placeholder with progress. |
| `waiting` | The relay does not hold it yet: its writer has not uploaded it, is offline, or was refused. | A placeholder. |
| `deleted` | A file deletion in the space's log names it. | That the file was deleted. |
| `erased` | Its reference is a personal value whose person was erased. | What the app shows for an erased field. |
| `damaged` | The bytes do not match the id, a chunk fails to open, or the relay answers `file_mismatch`. It names the member whose change carried the reference. | That the file is damaged. |

`deleted`, `erased` and the reference are part of the shared state, the same on every member that holds the same changes. `here`, `fetching`, `waiting` and `damaged` depend on what this member holds and has fetched: they are local information, which principle 3 lets a member show, and never part of the state. A read never waits for the network; `space.files.subscribe(file)` follows the state as it changes.

## Moving and copying an object

When an object with a file field moves to another space ([RFC 0016](0016-moving-an-object.md)) or a parent copies it into an ad-hoc space ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)), the member that moves or copies it seals the file again under a new file key, uploads it to the other space, and writes the new reference. The move or copy waits until the member holds the file, and is refused with `fileNotHere` when it cannot fetch it. The file stays in the old space's store, as the old values stay in its log.

A new key and a new id keep the relay from seeing that two spaces hold the same file. Carrying the same sealed file, with its id and key, was not taken (Q16): the relay could link the two spaces by the id, and a copy into an ad-hoc space would hand the sub-agent a key that also opens the file in its parent's space.

An embed in rich text names the object in its own space. When the document moves and the file's object does not, a member of the new space that is not a member of the old one sees the embed as not accessible, as it sees a reference into another space ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves)). An app moves the file's objects with the document.

## Deleting a file

### Deleting the object deletes nothing

A deleted object can be restored, and edits to it become visible again ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)); so its file stays. A file that a later write replaced stays too, and so does one that lost a conflict: the owner decided on 2026-11-29 that deleted content in ordinary fields stays in the encrypted history (NOC-525), and a file is no different, except that it takes room. Deleting the file whenever the SDK sees no current value naming it was not taken: a restore, an undo or a conflict a person still wants to read would find the file gone, and two members that see different changes would delete different files.

### A file deletion

A file goes only through a **file deletion**: a control change, so that the relay can read and check it without a key, and every member reaches the same verdict, as for a shred entry ([RFC 0008, "Shred entry"](0008-membership.md#shred-entry)). It cannot be undone, so it follows the shred's rules (Q9): a writer performs it, and a second account that holds an admin member in the space signs it off, or, when the only admin account is the performer's, a second account that holds a writer member; in a space whose members all belong to one account, that account signs it off itself and the deletion is provisional for 7 days, and can be taken back until a decision finalizes it ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)). GENESIS.md asks this of every job that cannot be undone. The SDK never writes a file deletion on its own: the app asks for it, for example when a person empties the trash.

Two entry types join RFC 0008's table. This draft numbers them 11 and 12 and leaves 9 and 10 to the draft RFC 0014, which is parked (Q14):

```text
file deletion (entry type 11)
├── 8  file ids           array of 32-byte file ids, sorted by bytes, no id twice, at least one
└── 9  sign-off           an account sign-off, as RFC 0003 gives it for a shred, over the
                          context "nocentraldb/file-deletion-sign-off", the space id, the
                          SHA-256 of the canonical CBOR of key 8, and the performer's member id

file deletion decision (entry type 12)
├── 8  deletion           change id of the provisional file deletion
└── 9  final              bool: true finalizes the deletion, false takes it back
```

| Entry type | Name | Right its author needs |
| --- | --- | --- |
| 11 | File deletion | writer, plus an admin account's sign-off |
| 12 | File deletion decision | admin, of the provisional deletion's performer's account |

- **On a member.** From an accepted file deletion on, the file reads `deleted` on every member. Once the deletion is final, each member deletes the sealed file from its store.
- **At the relay.** The relay checks the entry, appends it, and deletes the files from S3 and the `files` table once the deletion is final; it answers `file_deleted` for them from then on and refuses to store them again. A provisional deletion holds the files until the relay accepts the finalizing decision, no sooner than 7 days after the deletion, as for an erasure.
- **A deletion of a file the store never held** is valid: the file may still be waiting at its writer, which then never uploads it.

Lighter rules were weighed (Q9): any writer alone, at once, which lets one member or agent destroy every file of a space without anyone else agreeing; any admin alone, which still takes an irreversible step without a second account; and no file deletion at all until compaction or the deletion of the space, which keeps every file of every version for as long as the space lives.

### Erasure

A personal file's reference is a personal value, so the shred that erases its person makes it unreadable at once, on every member, and in the relay's backups, which never held the file key: the file reads `erased` ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). The bytes go too (Q10):

- **Members.** Before a member destroys the person key, it reads the person's file references in the space and deletes those files from its store. A member that never held the file has nothing to delete.
- **The relay.** The erasure writes a file deletion for the person's files beside the shred entry, signed off in the same sign-off request, so the relay deletes them once it accepts it ([RFC 0009, "Erasures"](0009-sdk-api.md#erasures) carries their ids in the request).

Deleting the bytes adds nothing a destroyed key does not already give against reading, but it frees the storage and leaves no ciphertext for a later key leak to open. It costs metadata: the relay learns which files belonged to the erased person, though never who that is. Leaving the unreadable files in place was not taken.

A file that is not personal is not reached by an erasure, as no unmarked value is ([RFC 0005, "Personal data in free text"](0005-schema-and-model-lock.md#personal-data-in-free-text)). A photo of a person in a field that is not personal stays, as a name in free text stays.

## Restores

A relay restored from a backup draws a new epoch ([RFC 0007, "Restores and the relay epoch"](0007-relay.md#restores-and-the-relay-epoch)). S3 has no point-in-time recovery, so after a restore the `files` table and the bucket can disagree:

- **A row whose object is gone,** because a file deletion after the restore point deleted it: the relay answers `file_missing`, removes the row, and the members re-push the deletion with their other changes.
- **An object without a row,** a file committed after the restore point: `file-upload` finds the object with the right checksum and commits it without an upload. The orphan sweep leaves `files/` alone for 35 days after a new epoch, so members have time to claim their files.
- **A file the relay lost,** for any reason: a member that holds it uploads it again when it meets `file_missing` for a file whose deletion it has not seen.

## What the relay sees

The relay holds no file key, so it reads no file. From the file store and its protocol it learns, beyond what [RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees) lists:

- **Each file's id and padded size,** which member uploaded it and when, and how many files and bytes each space holds.
- **Which member fetched which file, and when.** By default every member fetches every file, so this shows the rhythm of sync. With `files: "onDemand"` it shows when a member first opened a file.
- **Which change named a file, roughly,** from the timing: a writer uploads a file just before it pushes the change that names it.
- **Which files a file deletion removed,** and for an erasure, which files belonged to the erased person, never who the person is.

It never sees a file's name, media type, true size, key or bytes, nor which object or field holds it. A file in two spaces has two ids. On AWS, S3 sees what the relay sees, and keeps nothing of a deleted file unless its operator turns on versioning, which RFC 0007 leaves off.

## Cost and quota

Prices are those of [RFC 0007, "What it costs"](0007-relay.md#what-it-costs): S3 storage 0.023 USD per GB-month, 0.005 USD per thousand PUTs, 0.0004 USD per thousand GETs, data transfer out 0.09 USD per GB after the first 100 GB. Each file costs three messages to write and one per member to fetch, which the tables of RFC 0007 do not notice. Transfer dominates: every member that fetches a file downloads it once.

| Case | Stored | Fetched each month | Cost per month (USD) |
| --- | --- | --- | --- |
| One person with three devices and an agent imports 2 GB of images, then adds 200 MB a month | 2 GB, growing by 0.2 GB | the import once by three members, 6 GB; then 0.6 GB | about 0.05 for storage; about 0.55 once for the import, then 0.05 |
| RFC 0007's small team: spaces of 8 members, 1 GB of new files a month | growing by 1 GB | 7 GB | 0.02 more for each month of history, plus 0.63 |

The cost grows with the bytes written times the members that fetch them. A space of 100 members that shares a video of 100 MiB pays about 0.9 USD to deliver it.

**Quota (Q11).** The relay counts each space's stored file bytes, and the count of the spaces an identity created against a limit in its admission, `fileBytes`, beside its `spaces` ([RFC 0015](0015-relay-admission.md)). A commit that would exceed the limit is refused with `file_quota`, which the SDK reports as `fileQuota` in the space's status. The operator sets the default limit; the relay's own default is 5 GiB per identity. A limit per space only was not taken: an identity could create its allowed number of spaces and fill each. No limit until RFC 0015's quota design was not taken either: a file store is the easiest way to make a relay free storage for strangers. The quota bounds stored bytes, not transfer: nothing in this RFC bounds how often a member fetches a file again, and the operator pays for each fetch.

## What changes for developers

```ts
export const model = nc.model({
  notes: nc.collection({
    body: nc.richText({ vocabulary: { nodes: ["paragraph", "ncFile"], marks: ["bold"] } }),
  }),
  noteImages: nc.collection({
    note: nc.link("notes"),
    image: nc.file(),
  }),
  customers: nc.collection({
    name: nc.string().personal({ person: "self" }),
    passport: nc.file().personal({ person: "self" }),
  }),
});

const image = await space.files.add(bytes, { name: "whiteboard.jpg", type: "image/jpeg" });
const { ids } = await space.write((tx) => {
  tx.create(model.noteImages, { note, image });
});

const row = space.get(model.noteImages, ids[0]);     // { image: { id, name, type, size } }
const file = space.files.open(row.image);             // { state: "here" | "fetching" | "waiting" | ... }
if (file.state === "here") show(await file.blob());
```

- `nc.file()` declares a file field; `.personal({ person })` makes it personal. `ncdb model build` writes `ncdb/file` to the lock.
- `space.files.add` seals a file and returns it for a `write`; `space.files.open` and `space.files.subscribe` read its state and bytes; `space.files.delete(files)` asks for a file deletion, which needs a sign-off as an erasure does.
- `nc.open(..., { files: "onDemand" })` fetches files only when opened.
- `@nocentraldb/tiptap` gains `NcFile`, with the app's `place` function.
- New error codes: `fileTooLarge`, `fileNotHere`; the status reports `fileQuota` and files that wait for an upload.
- The Rust SDK has the same calls: `space.files().add(reader, FileMeta)`, `space.files().open(&File) -> FileState`.

## What this does not do

- **Deleting an object or replacing a file does not delete the file.** Only a file deletion or an erasure does, and the file stays in every copy until then.
- **An erasure reaches only personal files.** An image of a person in a field that is not personal stays, as unmarked text stays.
- **A file deletion does not reach** a device that never comes back online, a modified client that ignores it, a removed member that fetched the file and kept its key, copies made outside the database, or S3 versions an operator chose to keep.
- **A removed member** keeps the keys of the files whose references it received. The relay no longer lets it fetch, but if it obtains a copy of the relay's bucket, it can open those files.
- **Files do not travel in island mode** until the RFC on finding members designs it; until then a file written on an island reads `waiting` on other members until its writer reaches the relay.
- **The relay can withhold a file** from a member, as it can withhold changes. The member sees `waiting` or `fetching`, not a wrong file.
- **A member can upload a file no change names.** The quota bounds it, and the relay records who uploaded it.
- **No thumbnails, no deduplication, no edits in place, no reading a range** of a file before all of it has arrived. A browser that evicts a site's storage evicts its files with its database ([Browser apps and durability](../browser-durability.md)).

## Questions for the owner

Each question names its options; the first is the recommendation, which the text above describes.

- **Q1. Where do a file's bytes live?** (a) In a file store per space at the relay, beside the log; (b) in the log, as changes of up to 16 MiB; (c) outside NoCentralDB, in the app's storage.
- **Q2. Which key seals a file?** (a) A random key per file, carried in the reference; (b) a subkey of the space key; (c) a key derived from the file's bytes.
- **Q3. How are the chunks sealed?** (a) 64 KiB chunks, XChaCha20-Poly1305 with a random nonce each, the index and a last flag in the associated data; (b) libsodium's `secretstream`; (c) one AEAD over the whole file.
- **Q4. How is a file padded?** (a) Padmé; (b) to a multiple of 64 KiB; (c) not at all.
- **Q5. How large may a file be?** (a) 100 MiB; (b) 16 MiB; (c) 1 GiB, with multipart uploads.
- **Q6. Which member fetches which file?** (a) Every member every file, with `files: "onDemand"` as a choice per database; (b) on demand by default; (c) a choice per field in the schema. In each, `deleted` and `erased` are shared state and the other states are local information.
- **Q7. Which field types?** (a) `nc.file()`, a basic value that can be personal; (b) also `nc.files()`, a set of files; (c) `nc.image()` beside `nc.file()`.
- **Q8. What does a rich-text embed hold?** (a) A reference to an object with a file field, which `fromMarkdown` accepts in the form `![alt](ncdb:<space id>/<object id>/<field>)`, though it refuses every image today (NOC-588); (b) the file's reference itself.
- **Q9. How is a file deleted?** Deleting its object or replacing it keeps the file's bytes in the file store, in every option. (a) A file deletion signed off like an erasure, by the shred's rules, provisional for 7 days in a space with one account; (b) by any writer alone; (c) by any admin alone; (d) not at all until compaction or the space's deletion.
- **Q10. Does an erasure delete a personal file's bytes?** (a) Yes, at members and at the relay, which then learns which files belonged to the person; (b) no, the files stay as unreadable ciphertext.
- **Q11. How is the store bounded?** (a) A limit of stored bytes per identity, over the spaces it created, in its admission, 5 GiB by default; (b) a limit per space; (c) none until RFC 0015's quota design.
- **Q12. The names.** `nc.file`, `ncdb/file`, `space.files.add`, `open`, `subscribe` and `delete`, the states `here`, `fetching`, `waiting`, `deleted`, `erased` and `damaged`, the option `files: "onDemand"`, the errors `fileTooLarge`, `fileNotHere` and `fileQuota`, the node `ncFile`, the extension `NcFile` and the Markdown form `![alt](ncdb:<space id>/<object id>/<field>)`.
- **Q13. How does the relay check an upload?** (a) S3 checks the checksum, and the relay reads it back; (b) the relay reads and hashes every upload; (c) it does not check, and members find a damaged file.
- **Q14. Which entry types does a file deletion take?** (a) 11 and 12, leaving 9 and 10 to the parked draft RFC 0014; (b) 9 and 10, with RFC 0014 renumbered when it resumes.
- **Q15. How does an app write many files?** (a) `space.files.add` once per file, run at the same time, and one `write` that sets them all, with one upload per file; (b) also a call that seals a list of files, `space.files.addAll`, and relay requests that take a list.
- **Q16. What does a move or a copy do with a file?** (a) The member seals the file again under a new file key, uploads it to the other space and writes the new reference; (b) it carries the same reference and uploads the same sealed file, which lets the relay link the two spaces by its id.
- **Q17. The design details as drafted.** The details no other question names: that the file id is SHA-256 of the sealed file; the reference's CBOR keys; the sealed file's header and associated data; the relay's requests, messages, errors, S3 key, `files` table and CORS rule; the upload's course from `space.files.add` to `file-commit`, offline included; the bodies of entry types 11 and 12; the steps after a restore; what the relay sees; the Rust names; the out-of-scope list; and the name `fileBytes`. (a) As drafted; (b) the owner names the ones to rework.

## Agreement with GENESIS.md

- **The relay never reads content.** A file is sealed on the writer's device under a key that only the sealed payload carries; the relay stores and serves ciphertext and checks a hash.
- **Every copy converges.** The reference merges as a basic value, and `deleted` and `erased` follow from control changes every member folds the same way. Whether a member holds the bytes yet is local information, never part of the state.
- **Nothing is lost silently.** A file stays when its object is deleted or its value replaced; only a signed, signed-off file deletion or an erasure removes it, and the log names who did it.
- **The network stays off the read path.** A read answers at once from the member's copy, with the file's state, and every member holds every file by default. With `files: "onDemand"` a device holds only what it opened, and an app that chooses it shows a placeholder until the file arrives: this is the one place where a member may lack bytes of a space it belongs to, by its own choice.
- **A developer handles no keys.** The file key stays in the core; the app sees an id, a name, a type and a size.
- **Shred and audit.** A personal file is erased with its person. GENESIS.md lists what erasure does not reach; this RFC adds nothing to that list and names, under [What this does not do](#what-this-does-not-do), what a file deletion does not reach.

## Follow-up tickets

Once the owner decides, in order:

1. **A spike:** a presigned S3 PUT that fixes the SHA-256 checksum, from a browser with CORS; sealing and opening 100 MiB in chunks in a browser tab and on a phone, with the memory measured; and a test vector of the sealed file with independent libraries.
2. **The decided RFCs.** RFC 0003 gains the file key and the sealed file's format; RFC 0004 the file field's value; RFC 0005 `nc.file` and its personal form; RFC 0007 the three requests, the errors, the `files` table and the sweep after a new epoch; RFC 0008 entry types 11 and 12; RFC 0009 the calls, the states, the option, the errors and the erasure request's file ids; RFC 0013 the `ncFile` node, its Markdown form and `fromMarkdown`; RFC 0015 `fileBytes`; RFC 0016 moving an object with a file.
3. **The core:** the sealed format, the member's file store and fetching, the reference, and the fold of a file deletion and its decision.
4. **The relay:** the requests on SQLite and on AWS, the quota and the restore steps.
5. **Both SDKs**, then **`NcFile`** in `@nocentraldb/tiptap`.

## How it is tested

The build will be tested as every field type and relay request is: the convergence harness folds file deletions, their decisions and shreds in every order and checks that every member reads the same states; the relay's backend suite runs the requests on SQLite and on AWS; a test vector checks the sealed file against an independent implementation; and a browser test seals, uploads, fetches and opens a file of 100 MiB in Chromium, Firefox and WebKit.

## How this RFC relates to the others

It seals files with [RFC 0003](0003-keys-and-cryptography.md)'s primitives and its personal value, stores them beside [RFC 0007](0007-relay.md)'s log in its S3 bucket, merges the reference as [RFC 0004](0004-merge-rules-basic-types.md)'s basic value, declares it with [RFC 0005](0005-schema-and-model-lock.md)'s schema, adds control entries to [RFC 0008](0008-membership.md), keeps files beside [RFC 0006](0006-local-view.md)'s database, adds calls to [RFC 0009](0009-sdk-api.md), embeds files in [RFC 0013](0013-rich-text.md)'s documents, bounds them with [RFC 0015](0015-relay-admission.md)'s admission, and moves them with [RFC 0016](0016-moving-an-object.md). It leaves entry types 9 and 10 to the draft RFC 0014; if both are decided, a deletion of a space has to delete the space's files too.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0022` lists each decision whose topics name `rfc-0022`, with its date and its file.
