# RFC 0022: Files and images, as a field type and as embeds in rich text

REQUEST FOR COMMENTS · DECEMBER 2026 · Ticket NOC-537

This RFC gives NoCentralDB a place for files and images. An app that imports notes with images, or keeps a scan of a contract next to a customer, has nowhere to put the bytes today: no field type holds a file, and [RFC 0013](0013-rich-text.md) leaves images in rich text out of scope until there is a blob store. The RFC gives an app two building blocks: a small **inline file** in the log, such as a preview, and a **stored file** at the relay, such as the original. It says how each is written, sealed, synced and read; how a field and a rich-text embed refer to them, and what a member sees before the bytes arrive; how an app keeps a file on a device or lets it go; what moving, deleting and erasing do to a file; and what it costs at the relay.

It builds on the relay of [RFC 0007](0007-relay.md), whose large changes already travel through S3, and on the keys of [RFC 0003](0003-keys-and-cryptography.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0022 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-12-05. Inline files are built, in the 0.5 line. Stored files, the calls for an app's cache, the quota and `NcFile` are being built, in one lane reserved for them; the file deletion comes later, before files need deleting. RFC 0003, RFC 0004, RFC 0005, RFC 0007, RFC 0009, RFC 0013, RFC 0015 and RFC 0016 describe stored files; deleting them is deferred. [Follow-up tickets](#follow-up-tickets) is the build plan.

**At 0.1.** Not built. No release has a field for files, and rich text has no embeds; the [follow-up tickets](#follow-up-tickets) build them.

**Out of scope.** Anything that depends on a file's type: NoCentralDB does not read images, make previews or thumbnails, or know codecs; the app does, and stores what it makes as ordinary fields. Streaming a file while it is written, which is the stream field type's (`nc.stream`, reserved). Exchanging files directly between members in island mode, which waits for the RFC on finding members (RFC 0007). Deleting a whole space, which the draft RFC 0014 designs. Compaction, which the compaction RFC (NOC-546) designs. How an agent's MCP tools hand a file to a model ([RFC 0017](0017-mcp-server.md)).

## Summary

| Question | Answer |
| --- | --- |
| What is a file? | Bytes that an app writes once and never edits, with a name and a media type that NoCentralDB keeps but does not read. A new version is a new file. |
| What are the two building blocks? | An **inline file**, `nc.file({ inline: true })`: at most 256 KiB, in the log, so every member always holds it. A **stored file**, `nc.file()`: up to 1 GiB, at the relay, loaded on demand. An app typically keeps a preview inline and the original stored. |
| How is a stored file sealed? | Under a key of its own, 32 random bytes drawn for that file, in chunks of 64 KiB, each sealed with XChaCha20-Poly1305. The file is padded first, so its size tells the relay little. |
| Where does its key live? | In the field's value, inside the change's sealed payload, as every value does. The relay never holds it. |
| Where do its bytes live? | In the space's file store at the relay, beside the log, not in it; on AWS, in S3. On a member, sealed, beside its database, once loaded. |
| How does it travel? | In parts of 8 MiB that resume after a dropped connection, up and down. |
| Who holds it? | The member that wrote it, and each member whose app loads it or keeps it. The app decides what a device keeps; NoCentralDB tells it each file's size, whether it is local and when it was last opened. |
| What does a browser keep? | No stored file above 100 MiB, a limit the app can change. It seals and uploads such a file part by part as it goes, keeps no sealed copy, and saves it straight to disk when a person opens it online. |
| How does a field refer to it? | `nc.file()`, type `ncdb/file`: a basic value whose value is the file's reference: its id, its key, its size, its media type and its name. Both kinds can be personal. |
| How does rich text show a file? | An embed node that names an object and its file field, the way a mention names a person's object, and reads as `![alt](ncdb:<space id>/<object id>/<field>)` in Markdown. |
| What does a member see before the bytes arrive? | The name, media type and size at once, from its view, any inline preview the app stored, and the stored file's state: `here`, `remote`, `fetching`, `waiting`, `deleted`, `erased` or `damaged`. A read never waits for the network. |
| What does a move do? | It carries both: the reference and an inline file travel in the log, and the relay copies the stored file into the other space's store, so the app neither downloads nor uploads it. |
| How is a stored file deleted? | By a **file deletion**, a control change signed off like an erasure, or with the account's data. Deleting the object deletes nothing. |
| What does an erasure do? | A personal file is sealed under the person key, so the shred makes it unreadable at once; members and the relay then delete a stored file's bytes. |
| What does it cost? | On AWS, 0.023 USD per GB-month stored, and about 0.09 USD per GB for each member that loads it. The app or the relay's operator can set each identity a limit of stored bytes for the spaces it created; over it, only new stored files are refused. |
| What does the relay see? | Each stored file's id, padded size, uploader and upload time, which member loaded it when, and which files were copied or deleted. Never a name, a media type, a key or the bytes. Inline files it sees only as part of a change's size. |

## The problem

The first app that uses NoCentralDB imports notes whose images sit in S3 today. NoCentralDB has no place for them, so the import writes a placeholder with a description where an image was (NOC-537). Four things keep a file from being one more value:

- **A change is not the place for large files.** The relay accepts no change above 16 MiB ([RFC 0007, "Large changes"](0007-relay.md#large-changes)), and every member downloads every change of its spaces when it joins. A file in the log sits there for good: the log is append-only, and positions are dense ([RFC 0002](0002-change-and-log-format.md)).
- **The relay must not read it.**
- **A member may not hold the bytes.** A change that names a file can arrive before the file does, and a phone or a browser tab cannot hold every original of every space. GENESIS keeps the network off the read path, so a read must answer without waiting.
- **Files are large, and storage and transfer cost money.** A team that shares a gigabyte of images pays for every member that downloads it.

## Terms

| Term | Meaning in this RFC |
| --- | --- |
| File | Bytes an app writes once, with a name and a media type. It is never edited; a changed file is a new file. |
| Inline file | A file of at most 256 KiB whose bytes are the field's value, in the log. |
| Stored file | A file of up to 1 GiB whose bytes are in the space's file store, and whose reference is the field's value. |
| File key | 32 random bytes drawn for one stored file, which seal it. |
| Sealed file | The stored file, padded and sealed under its file key, in chunks: the bytes the relay stores and members exchange. |
| Part | 8 MiB of the sealed file, the last part shorter: the unit of upload, of resuming and of the file id. |
| File id | A hash over the sealed file's parts, 32 bytes. It names the stored file in a space's file store. |
| Reference | The value of a stored file's field: the file id, the file key, the size, the media type and the name. It travels inside the sealed payload of a change. |
| File store | The stored files of one space, at the relay and on each member, keyed by file id. It sits beside the log, not in it. |
| Local | A stored file is local on a member when the member holds its sealed bytes and they verified. |
| File deletion | A control change that deletes stored files from a space's file store, signed off like an erasure. |

## Two building blocks

An app chooses per field which kind of file it holds. The schema says it:

```ts
images: nc.collection({
  note: nc.link("notes"),
  preview: nc.file({ inline: true }),   // a preview the app made, at most 256 KiB, always local
  original: nc.file(),                  // the original, up to 1 GiB, loaded on demand
  summary: nc.string(),                 // anything else the app knows, such as a summary
}),
```

- **An inline file** is for what every member should always have: a preview, a thumbnail, an icon, a small attachment. It is in the log and syncs like any field, so it is local wherever the space is.
- **A stored file** is for the original. Its reference is in the log; its bytes are at the relay and on the devices that load them.
- **NoCentralDB knows nothing about file types.** There is no `nc.image()`, no codec and no preview made by the core. The app makes the preview, and stores what it learns about a file, such as its dimensions or a summary, in ordinary fields. An object with a file is valid without any of that, and the app can fill it in later.

The option `inline` is fixed once the field is added, as a field's type is: an inline field never becomes a stored one, nor the other way round ([RFC 0005, "The additive-change rule"](0005-schema-and-model-lock.md#the-additive-change-rule)). The lock records it as the field's key `inline: true`.

## The inline file

An inline file is the field's value, set and merged as a basic value: the last writer wins, and a write that loses stays readable as a conflict ([RFC 0004, "Basic values"](0004-merge-rules-basic-types.md#basic-values)). Its value is a CBOR map in RFC 0002's profile:

```text
inline file (CBOR map, argument 1 of a set)
├── 1 blocks        array of byte strings: the file in blocks of 65,536 bytes, the last one shorter;
│                   an empty file is one empty block
├── 2 size          uint: the file's length in bytes
├── 3 media type    text, such as "image/webp"; "application/octet-stream" when the app gives none
└── 4 name          text, optional: the file's name as the app gives it
```

- **At most 256 KiB.** A larger inline file is refused with `fileTooLarge`, naming the limit, before anything is written. A preview of 20 to 60 KiB fits several times over; a change stays far below the relay's 16 MiB.
- **In blocks of 64 KiB,** so a reader takes it block by block, as it takes a stored file's chunks.
- **It stays in the log.** Replacing or clearing it leaves the old bytes in the log, in every copy, until compaction, as every overwritten value stays ([RFC 0013, "Deleted text stays in the log"](0013-rich-text.md#deleted-text-stays-in-the-log)). A personal inline file is sealed under the person key, so erasing the person makes every version of it unreadable ([Erasure](#erasure)).
- **The relay sees it only as part of a change's size,** inside the sealed payload, padded as every payload is.

## How a stored file is sealed

The writing member seals the file before anything leaves its device:

1. It draws a **file key**, 32 random bytes from the operating system, as it draws a person key ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)).
2. It pads the file ([Padding](#padding)).
3. It cuts the padded file into chunks of 64 KiB, the last one shorter, and seals each chunk on its own ([Format of a sealed file](#format-of-a-sealed-file)).
4. It hashes each part of 8 MiB of the sealed bytes, and from those hashes the **file id**.

A key of its own for each file, carried in the reference, keeps the file apart from the space key's generations: rotating the space key does not touch it, a move carries it to another space without sealing it again ([Moving and copying an object](#moving-and-copying-an-object)), and a personal file goes with its person, since the person key seals its reference ([Erasure](#erasure)). A member removed from a space keeps the keys of the files whose references it received, as it keeps every change it received ([RFC 0003, "Removing a member and rotating the space key"](0003-keys-and-cryptography.md#removing-a-member-and-rotating-the-space-key)). Matrix seals attachments the same way: a fresh key per file, sent inside the encrypted event, with a SHA-256 hash of the ciphertext beside it ([Matrix, "Sending encrypted attachments"](https://spec.matrix.org/latest/client-server-api/#sending-encrypted-attachments)).

**Chunks.** A file is sealed in chunks so that no member, the browser included, needs the whole file in memory to seal, check or open it, and so that a member can check a download as it arrives and resume it after the last chunk that verified. The chunk size, 64 KiB, is age's ([age, "Payload"](https://github.com/C2SP/C2SP/blob/main/age.md#payload)): its 40 bytes of nonce and tag per chunk add 0.06 %. Each chunk's associated data names its index and whether it is the last, so chunks can neither be reordered nor cut off; this is the STREAM construction of Hoang, Reyhanitabar, Rogaway and Vizár (CRYPTO 2015), which age also follows. The chunks take a random nonce each, as everything a space key seals does, so the layout needs no counter. Two options were not taken: libsodium's `secretstream`, which does the same, but would add libsodium, or a port of it, beside the RustCrypto crates the core already uses; and one AEAD over the whole file, which needs the whole file in memory.

### Padding

The size of a sealed file is the one thing about it the relay learns without a key. The writer pads the file with zero bytes to the length the **Padmé** rule gives (Nikitin et al., "Reducing Metadata Leakage from Encrypted Files and Communication with PURBs", PETS 2019): it keeps the top bits of the length, about the logarithm of the logarithm of it, and rounds the rest up, so the padding is at most 12 % and, for large files, far less: about 3 % for a file of 1 GiB. The reference carries the true size, so a reader cuts the padding off. Padding to a multiple of 64 KiB was not taken, nor no padding.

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
part j       = bytes 8,388,608 × j up to 8,388,608 × (j + 1) of the sealed file
file id      = SHA-256("nocentraldb/file-id" || SHA-256(part 0) || SHA-256(part 1) || ... )
```

- **Every chunk but the last holds 64 KiB.** The last holds the rest, 1 to 65,536 bytes; an empty file is one empty last chunk. A sealed file whose chunks do not follow this is damaged.
- **Every part but the last holds 8 MiB** of the sealed bytes, without regard to chunk boundaries. A sealed file of up to 8 MiB is one part.
- **The file id is a hash of the parts' hashes,** so the relay can check it from the checksums S3 keeps for each part, without reading the bytes ([At the relay](#at-the-relay)), and every hash input starts with a context string, as in RFC 0003: the id's with `"nocentraldb/file-id"`, the first part's with the header. The SHA-256 of the whole sealed file was not taken: S3 keeps no such hash for an upload in parts, so the relay would have to read 1 GiB to check it.
- **The subkey** follows RFC 0003: no key serves two purposes, and the label is not a prefix of another label. The file key seals nothing else.
- **The suite** is RFC 0002's suite id, so a later suite can change the primitives without a new format version.

The core opens a chunk only after its tag verifies, and reports a stored file whose id, chunks or tags fail as `damaged`, naming the member who wrote the file into the space: of the references to it, live ones first, the one that arrived first on this device, also when no field refers to it any more (pm, 2026-12-21, NOC-853). A file has such a writer as long as a reference to it is folded in this device's view; in the old space after a move, and for the values of a person key that was deleted, none is, and a damaged file fails `keep` with `storedFileNoWriter` instead.

## How a field refers to a stored file

`nc.file()` declares a stored file's field, and `nc.file({ inline: true })` an inline file's; both are of type `ncdb/file`, rule 1, a basic value. A field holds one file. A list of attachments is a collection of objects, each with a file field and a link to its parent, which the app already declares the way it declares any child object.

The value of a set on a stored file's field is the reference:

```text
reference (CBOR map, argument 1 of a set)
├── 1 file id       32 bytes
├── 2 file key      32 bytes
├── 3 size          uint: the file's length in bytes, before padding
├── 4 media type    text, such as "image/jpeg"; "application/octet-stream" when the app gives none
└── 5 name          text, optional: the file's name as the app gives it, such as "receipt.pdf"
```

Keys 6 to 63 are "must understand" and keys from 64 up "may ignore", as in RFC 0004's arguments; the inline file's map follows the same rule from key 5 up. Clearing the field writes `null`.

- **It can be personal.** `nc.file().personal({ person })` seals the reference, and `nc.file({ inline: true }).personal({ person })` the inline file, under the person key, as [RFC 0003, "Personal value"](0003-keys-and-cryptography.md#personal-value) seals any basic value: the sealed value's plaintext is the value's canonical CBOR. A scan of a passport or a profile photo is then erased with the person ([Erasure](#erasure)). This widens [RFC 0005, "What the build checks"](0005-schema-and-model-lock.md#what-the-build-checks), which allows only the basic values `nc.string`, `nc.int`, `nc.float`, `nc.boolean` and `nc.oneOf` to be personal, by one more basic value.
- **It cannot be indexed** in v1. An index on a file's name or size can come later.
- **It reads as plain data.** `space.get` gives a stored file as `{ id, name, type, size }`, the file id as 64 lowercase hex digits, and an inline file as `{ name, type, size, bytes }`. The file key never reaches the app ([RFC 0003, "How the SDK hides keys"](0003-keys-and-cryptography.md#how-the-sdk-hides-keys)).

## How rich text shows a file

An image, or any other file, in a rich-text document is an **embed**: an inline node named `ncFile` with the attributes `space`, `id` and `field`, which name an object and its file field, and `alt`, the image's text for a reader who cannot see it. It holds no reference and no key. The editor shows the file by reading the object from the member's copy, as a mention shows a person's name ([RFC 0013, "Mentions"](0013-rich-text.md#mentions)). The SDK's TipTap extension `NcFile` does that through the app's `render` function, which can show an inline preview from another field of the object at once and the original once it is local. Pasting or dropping a file into the editor calls the app's `place` function, which creates the object in the collection the app chose, with whatever preview the app makes, and returns it, so the app decides where the file lives and who can see it.

In Markdown an embed reads `![alt](ncdb:<space id>/<object id>/<field>)`, beside the mention's `[@](ncdb:<space id>/<object id>)` ([RFC 0013, "Reading"](0013-rich-text.md#reading)). `nc.richText.fromMarkdown` accepts that form of image, and only that form; an image with any other URL stays refused with `invalidValue`, as [RFC 0013, "The first content"](0013-rich-text.md#the-first-content) refuses every image today. An import writes each image's object first, then the document that embeds it.

An embed that names an object, not a file, keeps each mechanism in one place: the file's key, its erasure and its deletion belong to the file field, and the document only points to it. A node that carries the reference itself was not taken: the file key would sit in the Yjs document, in its Markdown, which agents read, and in every update of its history, and deleting the image from the document would never let the file go, since deleted text stays in the log ([RFC 0013, "Deleted text stays in the log"](0013-rich-text.md#deleted-text-stays-in-the-log)).

## Storing and loading

### At the relay

The relay keeps a **file store** for each space, beside the log. A stored file is not a change: it has no position, no author sequence and no place in any member's fold. Only the reference, inside a change, says which object holds it. A file in the log, as a run of changes of up to 16 MiB each, was not taken: it could never be deleted, and every member that joins would download every file before it could read the space. Files kept outside NoCentralDB, in the app's own storage with the key in a field, were not taken either: the developer would handle keys, storage and their deletion.

Four requests join [RFC 0007's protocol](0007-relay.md#the-protocol), each a message of its own on the member's connection:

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

- **`file-upload`** needs a writer of the space, by the relay's membership table, as a push does. It carries each part's SHA-256 hash, part 0 first; hashes that do not hash to the id, or whose number is not the size's number of parts, are refused with `file_mismatch` before anything begins. The first call begins an upload in parts and records its member; the relay answers a presigned URL for parts it does not hold yet, valid for 15 minutes, each fixing the part's size and its SHA-256 checksum, the hash the member computed, so S3 itself refuses other bytes. A part's `n` is its index from 0, as the format numbers parts. A later call by the same member, after a dropped connection or once the URLs expired, answers only parts still missing: the upload **resumes**. An answer carries as many part URLs as fit into one of RFC 0007's messages; the member uploads those parts and calls `file-upload` again for the rest, as it does to resume, since a presigned URL runs to more than a kilobyte and a message holds at most 23 KiB. A call by another member for an upload already begun is refused with `not_allowed`. An upload that has received no part for 10 minutes is taken over by another writer whose hashes give the same id, so another holder can finish it: it begins anew for that member, and the parts the earlier member puts later fail. The relay answers `stored: true` when the space's store holds the file already.
- **`file-commit`** reads the checksums S3 keeps for the parts, computes the file id from them, compares it and the size with the request, finishes the upload, and records the file: its id, size, uploader and time. A file is in the store only once committed. Committing again is no error. An upload never committed is dropped after 7 days.
- **`file-fetch`** needs a current member of the space, any role. It answers a presigned GET URL valid for 5 minutes. The member checks every chunk as it reads, and resumes a broken download with a range request from the first chunk that did not verify, asking for a new URL when the old one has expired.
- **`file-copy`** needs a current member of the space `from` and a writer of the space `to`. The relay copies a committed file of `from`'s store into `to`'s store under the same id, without the member sending a byte, and counts it against `to`'s quota ([Moving and copying an object](#moving-and-copying-an-object)).
- **The largest sealed file** the relay accepts is the sealed size of a file of 1 GiB, 1,073,741,824 bytes, padded: 129 parts at most.

New errors join [RFC 0007, "The errors"](0007-relay.md#the-errors): `file_missing` (the store holds no committed file under that id), `file_deleted` (a file deletion removed it), `file_too_large`, `file_mismatch` (the parts do not match the id or the size) and `file_quota` ([Cost and quota](#cost-and-quota)).

**On AWS**, a stored file is an S3 multipart upload into the bucket of RFC 0007, begun with `ChecksumAlgorithm=SHA256` and finished under `files/<space id>/<file id>`. Each part's presigned `UploadPart` URL signs the headers `content-length` and `x-amz-checksum-sha256`, so S3 refuses other bytes, another checksum, no checksum or another length. `file-commit` reads each part's SHA-256 checksum and ETag with `ListParts`, computes the file id from the checksums, and completes the upload with both; the object's own checksum is S3's composite one, not the file id ([RFC 0007, "How stored files go to S3"](0007-relay.md#how-stored-files-go-to-s3)). A table `files`, keyed by space id and file id, holds the size, the uploader and the time, and the `spaces` item counts the space's stored bytes in the same transaction; an upload in progress is an item in RFC 0007's `uploads` table, and a lifecycle rule aborts multipart uploads left unfinished for 7 days. A copy is S3's own copy, inside the bucket. The bucket's CORS rule covers `files/` as it covers `frames/`, so a browser uploads and fetches with `fetch()`. The relay never reads a file's bytes: S3 checks each part's checksum on upload, and `file-commit` reads the checksums back. Reading every upload in Lambda to hash it was not taken: a file of 1 GiB takes minutes of a function's time.

### On a member

A member keeps the stored files it holds beside its database: in a directory natively, in the browser's private file system (OPFS) in the browser ([RFC 0006, "The browser"](0006-local-view.md#the-browser)), where it keeps none above the cache limit (see "Large files in a browser" below). It keeps them sealed and opens them on read, so the bytes of a file it releases or deletes stay ciphertext wherever a copy of the disk survives. Its database file holds the reference, and with it the file key, of every stored file it references in a field that is not personal, as it holds that field's other values. A personal file's reference is kept only while its person key is held, and a copy of the disk made before the person's shred keeps what it held, as it keeps every personal field ([RFC 0006, "What the view stores in plaintext"](0006-local-view.md#what-the-view-stores-in-plaintext)).

- **Where.** Natively the directory is `<database file>-files`. A stored file lies at `<space id>/<file id>`, both in lowercase hex, and holds its sealed bytes as the relay holds them. In a browser it is the folder `.nocentraldb-files/<name>` in the origin's OPFS root, `<name>` the database's name, a hidden folder of NoCentralDB's beside the app's own, as SQLite's pool is `.opfs-sahpool`; it holds the same names as natively. A download in progress lies under the same name with `.part` appended, and takes the file's name only once every chunk and the file id verified. A file being added lies at `<space id>/<16 random bytes>.adding`, in lowercase hex, until its last chunk is sealed, and then takes its own name; a store removes a leftover `.adding` on its next open.
- **What it records.** The member's SQLite file holds a table `stored_files` with one row for each stored file its store holds whole: its space, its file id, its sealed size, whether the relay committed it, and when this device last opened it. Only while no write has set the file, the row also holds its reference and when it was added. No fold computes it, and a database from before gains it empty.
- **When work stops.** A file's row is written before the file takes its name, and a store that opens drops a row whose file is not there whole. It also removes a file under its own name that has no row; nothing is lost, since the row is written before the name, so such a file was being let go by a release that stopped before the file went. In a browser the store does not tidy as it opens, which would cost a listing of every file: the first file call checks only its own file and row and answers, and the tidying runs after it, in the background, once per opening, and never touches a file the store is adding or downloading. A `.part` that fails its re-check, or ends inside a chunk, is cut back to the end of the last chunk that verified, and the download resumes from there. A download damaged in its size, its header or its id removes its `.part`; one that broke off, or whose next chunk failed, keeps the chunks that verified. An add that gets more or fewer bytes than its size removes its `.adding` at once. A file's row is written with whether the relay committed it in one step, and a rename that fails drops the row the same add or download wrote. A download of a file the store holds whole is refused, and touches nothing. A store runs at most one download and one add of the same file at a time; a second download is refused while the first runs, and none shares a `.part` or `.adding`.

- **Writing.** `space.files.add(bytes, { name, type })` seals a stored file into the member's store and returns a file to set in a `write`; it is local on the writing device. A file above a browser's cache limit is the exception (see "Large files in a browser" below). An inline file needs no call: the `write` sets its bytes, `{ bytes, name, type }`, as it sets any value. The SDK uploads a stored file before it pushes the first change that names it, so a member that receives the change can load the file at once. A stored file that no write sets is never uploaded and is deleted when the database closes. In a browser, where another tab can take the database over between the two calls, it is deleted 24 hours after it was added instead. A stored file above 1 GiB is refused with `fileTooLarge` before anything is written.
- **Without a relay.** `space.files.add` and the `write` that sets the file need no relay, as no `write` does, except for a file above a browser's cache limit. On the writing device the file reads `here` at once, and an embed that names its object shows it, before the relay has ever seen it. The SDK uploads the file once the relay is reachable, before it pushes the changes that name it. An import on a device that is offline therefore writes its notes, their previews, their originals and the embeds whole, and syncs them later; other members receive the previews with the notes, and can load each original once the note that names it arrives, since each file is committed before the change that names it is pushed, unless the relay refuses its upload (see "Pushing when a file waits" below).
- **Many files at once.** `space.files.add` seals one file and can run for many files at the same time. One `write` may set any number of them: a reference takes about 100 bytes of the change, so a `write` of a thousand images stays far below the change limit, and a larger one is split between objects as every `write` is ([RFC 0009, "One write, one change"](0009-sdk-api.md#one-write-one-change)). The SDK uploads the files of a push in parallel, a few parts at a time. A call that seals a list of files, and relay requests that take a list, were not taken: they would save the app a loop and the relay a few messages per file, which neither the cost nor the time of an import notices.
- **Loading on demand.** By default a member holds a stored file only when it wrote it or its app asked for it. `space.files.keep(file)` loads the file if it is not local and keeps it, and resolves once it is local. `space.files.release(file)` deletes the member's local copy; the reference, any inline preview and every other field stay, and `keep` loads the file again later. Nothing else releases a file: the SDK never evicts one on its own. A database opened with `files: "all"` keeps every stored file of its spaces, for a device that should hold a full copy, such as an agent on a server: it loads each file its spaces refer to beside the sync, with the same limit and waits as `keep`, a load `keep` waits for going first, and a file `release` deleted is loaded again on the next pass. Such a load never repeats without end: after `not_member` or `removed_member` its space is left out until the relay answers `added` for it, and any other refusal, `file_missing` included, or a failure of the store waits a backoff of its own, file by file (pm, 2026-12-21, NOC-853).
- **What the app's cache needs.** The cache's policy, its limit and what it evicts, is the app's. The SDK gives it what it needs to decide: `space.files.info(file)` gives the file's size, whether it is local, and when this device last opened it; `db.files.localSize()` gives the bytes of every stored file local on this device; and `db.files.subscribe(listener)` reports each load that finishes or fails, with the space, the file and its new state. When a file was last opened is local information: it never leaves the device.
- **Pushing when a file waits.** When the relay refuses an upload, with `file_quota` for example, the SDK pushes the change anyway, since a member's changes are pushed in order and a held change would hold every later one. The SDK keeps the sealed file, reports the refusal in the space's status, and uploads it again once the relay accepts. Other members see the file as `waiting` until then. A file above a browser's cache limit has no sealed copy to keep: `space.files.add` refuses it with `fileQuota`, and nothing is written.
- **Large files in a browser.** A browser keeps no stored file above the **cache limit**, 100 MiB, 104,857,600 bytes, unless the app opens the database with another `fileCacheLimit`. A file of 1 GiB need not fit into the browser's storage quota, which can hold less than that, and a large original does not belong in a note's cache. An account still stores files up to 1 GiB, and natively, and in a Tauri app, a member keeps any file as above.
  - **Writing.** `space.files.add` takes such a file as a `Blob`, such as the `File` a person picked, seals it chunk by chunk and uploads each part as it goes, without writing a sealed copy into the browser's storage. It needs the relay, resumes a broken connection within the call, and returns the file once the upload is committed; the file reads `remote` on this device from then on. A tab closed or reloaded during the upload ends it, and the next `add` starts again from the beginning; the relay drops the parts already uploaded when the unfinished upload expires. Resuming across a reload would need another format and was not taken now. Before the upload, the app may tell its user the limits; NoCentralDB does not refuse the file for its size below 1 GiB.
  - **Reading.** `space.files.keep` refuses such a file with `notCacheable`, and `files: "all"` skips it. Offline, the app shows that the file needs a connection. Online, `space.files.save(file, sink)` downloads it, checks and decrypts it chunk by chunk, and writes it straight to a `WritableStream` the app gets from a save dialog or a service worker, as a normal download, not into the member's store. `save` serves any file, local or not.
  - **What the note shows** is the app's: a preview it stored inline, for an image, or a link.

### What a member sees before the bytes arrive

The reference and every inline file are in the member's view as soon as the change that carries them is folded, so the name, the media type, the size and any preview read at once. A stored file's bytes read through `space.files.open(file)`, which answers at once, from the member's copy, with the file's **state**:

| State | Meaning | What the app shows |
| --- | --- | --- |
| `here` | The file is local. `bytes()`, `blob()` and `stream()` open it. | The file. |
| `remote` | The relay holds it and this member does not. `keep` loads it, except a file above the cache limit in a browser, which `keep` refuses with `notCacheable`. | The preview, or a placeholder. |
| `fetching` | The member is loading it, with the bytes so far. | The preview, with progress. |
| `waiting` | The relay does not hold it yet: its writer has not uploaded it, is offline, or was refused. | The preview, or a placeholder. |
| `deleted` | A file deletion in the space's log names it. | That the file was deleted. |
| `erased` | Its reference is a personal value whose person was erased. | What the app shows for an erased field. |
| `damaged` | The bytes do not match the id, a chunk fails to open, or the relay answers `file_mismatch`. It names the member who wrote the file into the space, whose reference arrived first on this device. | That the file is damaged. |

`deleted`, `erased` and the reference are part of the shared state, the same on every member that holds the same changes. `here`, `remote`, `fetching`, `waiting` and `damaged` depend on what this member holds and has loaded: they are local information, which principle 3 lets a member show, and never part of the state. A read never waits for the network; `space.files.subscribe(file)` follows one file's state as it changes.

## Moving and copying an object

`space.move` carries an object's files to the other space ([RFC 0016](0016-moving-an-object.md)), and so does a copy into an ad-hoc space ([RFC 0003, "Sub-agents get an ad-hoc space"](0003-keys-and-cryptography.md#sub-agents-get-an-ad-hoc-space)):

- **An inline file and a reference travel in the log,** as the current value of their fields, as a move carries every field. A personal one is sealed again under the person key of the other space, as RFC 0016 does for every personal field.
- **A stored file is copied by the relay.** Before it writes the move, the SDK asks `file-copy` for each stored file the object holds, so the other space's store holds the same sealed file under the same id, and the reference stays valid there. The app neither downloads nor uploads it, and the moving member need not hold it locally. The file stays in the old space's store. The move's own checks come before any copy. A file whose upload is still open goes up first, as the push uploads it, and is copied then; one whose upload the relay refused ends the move with that refusal. A copy the relay refuses (`file_quota` as `fileQuota`; `not_member`, `removed_member` or `not_allowed` as `notAllowed`), a relay out of reach, a space whose genesis the relay did not admit, a connection that ends while the move waits, or a copy or upload that keeps failing on the way (`unavailable`) leaves the move unwritten, and `space.move` fails; the copies made so far stay, which is harmless, since the next move asks for them again and the relay answers a copy its store holds already without counting it twice. A device that holds the file whole keeps a copy of its own in the new space's store, where the file reads `here`; one that does not reads it `remote` there (pm, 2026-12-22, NOC-954).
- **A move back** writes a file field only when it differs from what the space moved back into read of it when the object left, as RFC 0016 writes every basic value of a move back, and asks `file-copy` as any move does. That space's store still holds an unchanged file under the same id, so the relay copies nothing and counts nothing for it; a file set while the object was away is copied back like any moved file; and a device that released its copy reads the file `remote` there and loads it from that store ([RFC 0016, "Its files"](0016-moving-an-object.md#its-files); NOC-581).

The relay copying the file shows it that the two spaces hold the same file. The member sealing the file again under a new key in the other space was not taken: it hides that link, but the moving device would have to download and upload every original, up to 1 GiB each, which a phone moving a folder of notes cannot do.

An embed in rich text names the object in its own space. When the document moves and the file's object does not, a member of the new space that is not a member of the old one sees the embed as not accessible, as it sees a reference into another space ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves)). An app moves the file's objects with the document.

## Deleting a file

### Deleting the object deletes nothing

A deleted object can be restored, and edits to it become visible again ([RFC 0004, "Creating and deleting an object"](0004-merge-rules-basic-types.md#creating-and-deleting-an-object)); so its files stay. A stored file that a later write replaced stays too, and so does one that lost a conflict: the owner decided on 2026-11-29 that deleted content in ordinary fields stays in the encrypted history (NOC-525), and a stored file's bytes stay the same way, though they sit beside the log. An inline file is in the log, so it stays as every old value does. Deleting the file whenever the SDK sees no current value naming it was not taken: a restore, an undo or a conflict a person still wants to read would find the file gone, and two members that see different changes would delete different files.

### A file deletion

A stored file goes through a **file deletion**, `space.files.delete(files)`: a control change, so that the relay can read and check it without a key, and every member reaches the same verdict, as for a shred entry ([RFC 0008, "Shred entry"](0008-membership.md#shred-entry)). It cannot be undone, so it follows the shred's rules: a writer performs it, and a second account that holds an admin member in the space signs it off, or, when the only admin account is the performer's, a second account that holds a writer member; in a space whose members all belong to one account, that account signs it off itself and the deletion is provisional for 7 days, and can be taken back until a decision finalizes it ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account)). GENESIS.md asks this of every job that cannot be undone. The SDK never writes a file deletion on its own: the app asks for it, for example when a person empties the trash. The first release of files need not ship it; until it does, a stored file stays in the store until its account's data is deleted ([An account's files](#an-accounts-files)).

Two entry types join RFC 0008's table. They take 11 and 12 and leave 9 and 10 to the draft RFC 0014, which is parked:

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
- **An inline file is not deleted this way.** Its bytes are in the log and stay there as ciphertext until compaction. A personal inline file becomes unreadable when its person is erased.

Lighter rules were weighed: any writer alone, at once; any admin alone; and no file deletion at all until compaction or the deletion of the space.

### An account's files

When an account is deleted, its stored files go with the rest of what the relay keeps about it, within the 30 days the relay promises for an account's data: every stored file in a space whose members all belong to that account. A file in a space that other accounts still use stays, as the space's log stays for them. That deletion at the relay is designed with the rest of an account's deletion, and built when the first real request arrives (NOC-794).

### Erasure

A personal file's value is a personal value, so the shred that erases its person makes it unreadable at once, on every member, and in the relay's backups, which never held a file key: the file reads `erased`, an inline one as any erased field reads ([RFC 0003, "Shredding a person's key"](0003-keys-and-cryptography.md#shredding-a-persons-key)). A stored file's bytes go too:

- **Members.** Before a member destroys the person key, it reads the person's references in the space and deletes those files from its store. A member that never held the file has nothing to delete.
- **The relay.** The erasure writes a file deletion for the person's stored files beside the shred entry, signed off in the same sign-off request, so the relay deletes them once it accepts it ([RFC 0009, "Erasures"](0009-sdk-api.md#erasures) carries their ids in the request).

Deleting the bytes frees the storage. It costs metadata: the relay learns which files belonged to the erased person, though never who that is. Leaving the unreadable files in place was not taken.

A file that is not personal is not reached by an erasure, as no unmarked value is ([RFC 0005, "Personal data in free text"](0005-schema-and-model-lock.md#personal-data-in-free-text)). A photo of a person in a field that is not personal stays, as a name in free text stays.

## Restores

A relay restored from a backup draws a new epoch ([RFC 0007, "Restores and the relay epoch"](0007-relay.md#restores-and-the-relay-epoch)). S3 has no point-in-time recovery, so after a restore the `files` table and the bucket can disagree:

- **A row whose object is gone,** because a file deletion after the restore point deleted it: the relay answers `file_missing`, removes the row, and the members re-push the deletion with their other changes.
- **An object without a row,** a file committed after the restore point: `file-upload` finds the object, checks its parts' checksums against the id, and commits it without an upload. The orphan sweep leaves `files/` alone for 35 days after a new epoch, so members have time to claim their files.
- **A file the relay lost,** for any reason: a member that holds it uploads it again when it meets `file_missing` for a file whose deletion it has not seen.

## What the relay sees

The relay holds no file key, so it reads no file. From the file store and its protocol it learns, beyond what [RFC 0007, "What the relay sees"](0007-relay.md#what-the-relay-sees) lists:

- **Each stored file's id and padded size,** which member uploaded it and when, and how many files and bytes each space holds.
- **Which member loaded which file, and when.** Files load on demand by default, so this shows roughly when a member first opened a file.
- **Which change named a file, roughly,** from the timing: a writer uploads a file just before it pushes the change that names it.
- **Which spaces hold the same file,** from each `file-copy`.
- **Which files a file deletion removed,** and for an erasure, which files belonged to the erased person, never who the person is.

It never sees a file's name, media type, true size, key or bytes, nor which object or field holds it. An inline file it sees only as part of a change's padded size. On AWS, S3 sees what the relay sees, and keeps nothing of a deleted file unless its operator turns on versioning, which RFC 0007 leaves off.

## Cost and quota

Prices are those of [RFC 0007, "What it costs"](0007-relay.md#what-it-costs): S3 storage 0.023 USD per GB-month, 0.005 USD per thousand PUTs, 0.0004 USD per thousand GETs, data transfer out 0.09 USD per GB after the first 100 GB. A stored file costs one PUT per part and a few messages to write, and one GET and a message per member that loads it, which the tables of RFC 0007 do not notice. A copy inside the bucket costs a PUT and no transfer. Transfer dominates, and it is paid only for the members that load a file. An inline file costs what its change costs.

| Case | Stored | Loaded each month | Cost per month (USD) |
| --- | --- | --- | --- |
| One person with three devices and an agent imports 2 GB of originals, then adds 200 MB a month; one other device opens a quarter of them | 2 GB, growing by 0.2 GB | 0.5 GB once, then 0.05 GB | about 0.05 for storage; about 0.05 once, then less than 0.01 |
| RFC 0007's small team: spaces of 8 members, 1 GB of new originals a month, each opened on 3 other devices | growing by 1 GB | 3 GB | 0.02 more for each month of history, plus 0.27 |

The cost grows with the bytes written and the bytes loaded. A space of 100 members in which every device loads a video of 1 GiB pays about 9.6 USD to deliver it.

**Quota.** NoCentralDB sets no limit of its own. The relay counts each space's stored file bytes, and the count of the spaces an identity created against a limit, `fileBytes`. The app's backend passes the limit in the identity's admission token, beside its `spaces` ([RFC 0015](0015-relay-admission.md)), as version 2 of the admission, `ncdb-admit-2` ([RFC 0015, "The admission"](0015-relay-admission.md#the-admission)), and the operator's configuration gives it where the admission names none, in `NCDB_FILE_BYTES`: when both name a limit, the admission's wins. With neither, there is no limit.

- **Usage.** The relay counts the stored bytes per identity and reports them to its operator, so an operator that serves several apps can compare their usage.
- **Over the limit,** a member can still read, load and keep every file, and nothing is deleted because of the limit. Only new stored files are refused: a commit or a copy that would exceed the limit is refused with `file_quota`, which the SDK reports as `fileQuota` in the space's status, and the file waits on its writer until the limit is raised or files are deleted; in a browser, a file above the cache limit is refused at `space.files.add` with `fileQuota`, and nothing is kept.

A limit per space only was not taken: an identity could create its allowed number of spaces and fill each. No limit until RFC 0015's quota design was not taken either. The quota bounds stored bytes, not transfer: nothing in this RFC bounds how often a member loads a file again, and the operator pays for each load.

## What changes for developers

```ts
const original = await space.files.add(bytes, { name: "whiteboard.jpg", type: "image/jpeg" });
const preview = { bytes: await makePreview(bytes), name: "whiteboard.webp", type: "image/webp" };
const { ids } = await space.write((tx) => {
  tx.create(model.images, { note, preview, original });
});

const row = space.get(model.images, ids[0]);    // { preview: { bytes, ... }, original: { id, name, type, size } }
show(row.preview.bytes);                         // always local
const file = space.files.open(row.original);     // { state: "here" | "remote" | "fetching" | ... }
if (file.state === "remote") await space.files.keep(row.original);
```

- `nc.file()` declares a stored file's field, `nc.file({ inline: true })` an inline file's; `.personal({ person })` makes either personal. `ncdb model build` writes `ncdb/file`, and `inline: true` where it is set, to the lock.
- `space.files.add` seals a stored file and returns it for a `write`; `space.files.open` and `space.files.subscribe` read its state and bytes; `space.files.keep` and `space.files.release` keep a local copy or let it go; `space.files.info`, `db.files.localSize` and `db.files.subscribe` serve the app's cache; `space.files.delete(files)` asks for a file deletion, which needs a sign-off as an erasure does.
- `nc.open(..., { files: "all" })` keeps every stored file local.
- `space.move` carries files without the app doing anything.
- `@nocentraldb/tiptap` gains `NcFile`, with the app's `render` and `place` functions.
- `space.files.save(file, sink)` writes a file's bytes to a sink, a download straight to disk; `nc.open(..., { fileCacheLimit })` sets the largest file a browser keeps, 100 MiB by default.
- New error codes: `fileTooLarge`; in a browser, `notCacheable` for `keep` above the cache limit, `unavailable` for `add` above it, or `save` of a file that is not local, while the relay cannot be reached, and `fileQuota` for `add` above it when the relay refuses the commit for the quota; the status reports `fileQuota` and files that wait for an upload.
- The Rust SDK has the same calls: `space.files().add(reader, FileMeta)`, `space.files().open(&File) -> FileState`, `keep`, `release` and `info`.

## What this does not do

- **Deleting an object or replacing a file does not delete the file.** Only a file deletion, an account's deletion or an erasure removes a stored file, and it stays in every copy that holds it until then.
- **An inline file is never deleted before compaction.** Its old versions stay in the log as ciphertext, in every copy; a personal one becomes unreadable with its person.
- **An erasure reaches only personal files.** An image of a person in a field that is not personal stays, as unmarked text stays.
- **A file deletion does not reach** a device that never comes back online, a modified client that ignores it, a removed member that loaded the file and kept its key, copies made outside the database, or S3 versions an operator chose to keep.
- **A removed member** keeps the keys of the files whose references it received. The relay no longer lets it load them, but if it obtains a copy of the relay's bucket, it can open those files.
- **A browser keeps no file above the cache limit.** Such a file opens only online, saved straight to disk, and a tab closed or reloaded during its upload starts the upload again.
- **A member does not hold every original** of its spaces unless it keeps them. In island mode, or while the relay is out of reach, it can open only what is local; previews in inline files stay readable.
- **Files do not travel in island mode** until the RFC on finding members designs it; until then a file written on an island reads `waiting` on other members until its writer reaches the relay.
- **The relay can withhold a file** from a member, as it can withhold changes. The member sees `waiting` or `fetching`, not a wrong file.
- **A member can upload a file no change names.** The quota bounds it, and the relay records who uploaded it.
- **No previews, no deduplication, no edits in place, no reading a range** of a stored file before all of it has arrived. A browser that evicts a site's storage evicts its files with its database ([Browser apps and durability](../browser-durability.md)).

## Agreement with GENESIS.md

- **The relay never reads content.** A file is sealed on the writer's device under a key that only the sealed payload carries; the relay stores, copies and serves ciphertext and checks hashes.
- **Every copy converges.** A file's value merges as a basic value, and `deleted` and `erased` follow from control changes every member folds the same way. Whether a member holds a stored file is local information, never part of the state.
- **Nothing is lost silently.** A file stays when its object is deleted or its value replaced; only a signed, signed-off file deletion, an account's deletion or an erasure removes it, and the log names who did the first and the last.
- **The network stays off the read path.** A read answers at once from the member's copy: the reference, every inline file and the stored file's state. GENESIS says every member keeps the complete encrypted log, and the log stays complete. A stored original is not in the log, and by default a device holds only the originals its app keeps, so an app shows a preview or a placeholder until it loads one.
- **A developer handles no keys.** The file key stays in the core; the app sees an id, a name, a type, a size and the bytes.
- **Shred and audit.** A personal file is erased with its person. GENESIS.md lists what erasure does not reach; this RFC adds nothing to that list and names, under [What this does not do](#what-this-does-not-do), what a file deletion does not reach.

## Follow-up tickets

Inline files come first, in the 0.5 line: their part of the decided RFCs (RFC 0004, RFC 0005 and RFC 0009), of the core and of both SDKs (NOC-803). The rest follows now, in order, in one lane reserved for it (NOC-846). The first app needs images first, for an import and for daily use; the field knows no file types, so that sets only the order of examples and tests, not the design:

1. **A spike:** a presigned S3 part upload that fixes the part's SHA-256 checksum, from a browser with CORS, and the checksums S3 gives back; sealing, uploading, resuming and opening 1 GiB in chunks in a browser tab and on a phone, with the memory measured; and a test vector of the sealed file and the file id with independent libraries.
2. **The decided RFCs.** RFC 0003 gains the file key and the sealed file's format; RFC 0004 the file field's values; RFC 0005 `nc.file`, its option `inline` and its personal form; RFC 0007 the four requests, the errors, the `files` table, the lifecycle rule and the sweep after a new epoch; RFC 0009 the calls, the states, the option and the errors; RFC 0013 the `ncFile` node, its Markdown form and `fromMarkdown`; RFC 0015 `fileBytes`; RFC 0016 moving an object with a file.
3. **The core:** the inline file, the sealed format, the member's file store and loading, the reference, and the copy on a move.
4. **The relay:** the requests on SQLite and on AWS, and the quota.
5. **Both SDKs**, with the calls for an app's cache, then **`NcFile`** in `@nocentraldb/tiptap`.
6. **Later, before files need deleting:** the file deletion and its decision, with RFC 0008's entry types 11 and 12, `space.files.delete`, the state `deleted`, the error `file_deleted`, the erasure request's file ids, and the condition that a member uploads a file again on `file_missing` only when it has not seen the file's deletion, in the decided RFCs; the restore steps for deleted files; and an account's files with the account's deletion (NOC-794).

## How it is tested

The build will be tested as every field type and relay request is: the convergence harness folds file values, file deletions, their decisions and shreds in every order and checks that every member reads the same states; the relay's backend suite runs the requests on SQLite and on AWS, an upload broken off and resumed included; a test vector checks the sealed file and the file id against an independent implementation; a browser test seals, uploads, loads and opens a file at the cache limit, and seals and uploads a file of 1 GiB without a sealed copy and saves it to a sink, in Chromium, Firefox and WebKit.

## How this RFC relates to the others

It seals files with [RFC 0003](0003-keys-and-cryptography.md)'s primitives and its personal value, stores them beside [RFC 0007](0007-relay.md)'s log in its S3 bucket, merges a file's value as [RFC 0004](0004-merge-rules-basic-types.md)'s basic value, declares it with [RFC 0005](0005-schema-and-model-lock.md)'s schema, adds control entries to [RFC 0008](0008-membership.md), keeps files beside [RFC 0006](0006-local-view.md)'s database, adds calls to [RFC 0009](0009-sdk-api.md), embeds files in [RFC 0013](0013-rich-text.md)'s documents, bounds them with [RFC 0015](0015-relay-admission.md)'s admission, and moves them with [RFC 0016](0016-moving-an-object.md). It leaves entry types 9 and 10 to the draft RFC 0014; if both are decided, a deletion of a space has to delete the space's files too.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0022` lists each decision whose topics name `rfc-0022`, with its date and its file.
