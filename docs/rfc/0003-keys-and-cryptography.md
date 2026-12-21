# RFC 0003: Keys and cryptography

REQUEST FOR COMMENTS · NOVEMBER 2026 · nocentraldb.io

Which keys NoCentralDB uses, who holds them, and which audited primitives use them.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built: the member key and its key record, in the keystores of macOS, Windows and Linux, in a key file and in the browser's IndexedDB; key envelopes, the key chain and rotation; person keys, shreds and the account sign-off; accounts, the recovery key and pairing; invitations; the relay's authentication; in the core, the file key and the sealed file of a stored file ([The file key](#the-file-key)), sealed and checked chunk by chunk, which the SDKs do not use yet. Not built: the keystores of iOS and Android; the space-key backup's derivation and hybrid seal; local ad-hoc spaces and personal fields in ad-hoc copies; `db.workOrders.erase`, since the Rust SDK erases with `Db::erase` until work orders exist; the notices for moving data between spaces and for invitations; and the hybrid post-quantum suite, which this RFC only reserves.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0003: Keys and cryptography](https://github.com/nocentraldb/nocentraldb/discussions/126), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

GENESIS.md reserves crypto, key handling and formats for the owner, and the owner decided everything this RFC says. It builds on the change of [RFC 0002](0002-change-and-log-format.md) and uses its terms without defining the bytes: a change's **header** is the part the relay can read, its **payload** the part only members can read, and a **control change** (kind 1) is a signed change whose body the relay reads because it needs it to check membership, serve key envelopes or delete a person-key record. Each choice below says why it was made and, where a reader would ask, which options were not taken.

We do not design a new protocol or a new primitive. [Primitives](#primitives) names each construction, its crate and its audits. Our work is to combine them correctly and to say plainly where the combination stops protecting you.

## The ideas behind this RFC

You do not need to know cryptography to follow this RFC. These ideas carry it:

- **A key pair: one half to keep, one half to share.** A key pair has a private key, which stays with its owner and never leaves the device, and a public key, which anyone may have. Each member has two such pairs. With the first it signs: anyone can check the signature with the public key. The second lets others encrypt something that only this member can open.
- **One shared key for a space.** Encrypting every change once for each member would not scale. So each space has one symmetric key, the space key: the same key locks and unlocks, and every member of the space holds it. It encrypts the content of every change in the space.
- **Handing a key to a new member.** The space key never travels in the clear. An admin encrypts it to the new member's public key, which this RFC calls wrapping, and the result, a key envelope, is stored on the relay. Only that member can open it; the relay stores envelopes it cannot open.
- **Rotating instead of taking back.** A key a member once had cannot be taken out of its memory. When a member leaves, the space therefore gets a new space key, a new generation, wrapped only for the members who stay. The removed member keeps what it could read before and cannot read anything written under the new key.
- **Devices and the person behind them.** Each device and each agent has its own member key. A person's account key vouches for which member keys belong to that person, so a new device needs no new identity. A recovery code the person keeps restores the account when every device is lost.
- **Deriving keys instead of storing more.** Where the design needs a key for one narrow purpose, it derives it from an existing key with a fixed recipe (HKDF), so that purposes never mix and nothing extra has to be stored.
- **Erasing by destroying a key.** Personal fields are encrypted with a key of their own per person and space, the person key. Encrypted copies may sit on many devices and in backups. Once every member destroys that one small key, all those copies become unreadable, except where someone kept the key ([Shredding a person's key](#shredding-a-persons-key)). This is how erasure works.
- **Proven building blocks only.** [Primitives](#primitives) names each primitive, its crate, the audits it has had and the ones it lacks.

The sections below define each key, who holds it and what it protects.

## Summary

- Every **member**, a device or an agent, has its own **member key**: a signing key and a key-agreement key. It is created on the member and never leaves it.
- Every person who uses NoCentralDB has an **account key**. It certifies which member keys belong to the account, and it signs decisions that need a person, such as the sign-off of an erasure. The account's identity is a **recovery key** that derives from a recovery code the person keeps; it signs which account key is current.
- Every space has a **space key**, a random symmetric key with numbered generations. Each member receives the current generation wrapped to its own member key. When a member leaves, the space key rotates to a new generation that the removed member never receives.
- Every person whose data is marked personal has a **person key** in each space that holds such data. It encrypts that person's personal fields. Destroying it is the erasure.
- Every stored file, an original of up to 1 GiB that sits at the relay beside the log, has a **file key** of its own: 32 random bytes that seal it in chunks. The key travels inside the field's value, in the sealed payload of a change, so the relay never holds it.
- A change is encrypted with the space key and then signed with the author's member key. The relay checks the signature and the membership; it never holds a key that decrypts anything.
- The primitives are Ed25519 for signatures, HPKE (RFC 9180) with X25519 to wrap keys for a member, XChaCha20-Poly1305 to encrypt content, and HKDF-SHA256 to derive subkeys. The space-key backup alone adds Argon2id, to derive its key from the recovery code, and HPKE with X-Wing, a hybrid of X25519 and ML-KEM-768, to seal it.
- The SDK creates, stores, wraps, rotates and destroys all of these keys. A developer never sees key bytes.

## What this protects, and against whom

The design protects content against:

- **The relay, its operators and its backups.** They store and forward ciphertext and key envelopes they cannot open.
- **Anyone who copies the relay's data**, through a breach or a stolen backup.
- **Members of other spaces.** A member holds keys only for its own spaces.
- **A member removed from a space**, for everything written after the space key rotated.

It does not protect against:

- **A member of the space.** Every member can read everything in its spaces. That is the point of a full copy.
- **The member's own device and operating system.** A process that runs as you can read what you can read (RFC 0001, "What it is not"). In Node.js, the program the macOS keychain checks is the Node.js binary that runs the SDK, not the app.
- **Metadata.** The relay sees which member key is in which space, who writes when and how much, and how many members a space has. From the key material it stores, it also sees:
  - for each key envelope, the member id it is for and the generation it carries, so it knows when the space key rotates and who received each generation;
  - for each person-key record, its person-key id, its generation and the member id that wrote it, so it knows how many people have personal data in the space, and when a record is added, re-wrapped or shredded (it never learns who the person is);
  - for each shred entry, which person-key id was destroyed, which accounts signed it off, and which members acknowledged it;
  - for each stored file, its file id and padded size, which member uploaded it and when, and which member loaded it when ([RFC 0022, "What the relay sees"](0022-files-and-images.md#what-the-relay-sees)).

  These ids sit outside the encryption on purpose: the relay needs them to serve each member its own envelopes and to keep the person-key store.
- **A future quantum computer.** See [Not post-quantum in v1](#not-post-quantum-in-v1).

## The keys

| Key | Kind | Who creates it | Where it lives | What it can do |
| --- | --- | --- | --- | --- |
| Member key | Ed25519 signing key and X25519 key-agreement key | The member (device or agent), on itself | The member's platform keystore, or a key file that a headless agent names; never leaves the member | Sign the member's changes; receive wrapped space keys |
| Account key | Ed25519 signing key | The person's first device, when the account is created; a new one after a device is lost | The account's devices | Certify the account's member keys; sign off irreversible work orders |
| Recovery key | Ed25519 signing key, the account's identity | Derived from the recovery code, on the device where the code is entered | Held by no device: it is derived when needed and forgotten, and the devices keep only its public half | Sign the account key statement that names the current account key |
| Space key | 256-bit random symmetric key, one per generation | The member that creates the space, then the member that rotates it | Wrapped to each member key in the space's key envelopes; unwrapped only inside each member | Encrypt and decrypt the space's changes |
| Person key | 256-bit random symmetric key | The member that first writes a personal field for that person in that space | The space's person-key store, wrapped under the current space key; unwrapped only inside each member | Encrypt and decrypt that person's personal fields; destroying it erases them |
| File key | 256-bit random symmetric key, one per stored file | The member that adds the stored file | In the reference, the value of the file's field, inside the change's sealed payload; under the person key too when the field is personal | Seal and open that one stored file |

![Which key protects which: the account key certifies member keys; a member key receives each space key generation in a key envelope; a generation encrypts the previous generations in the key chain, derives the content key and wraps the person keys; the content key encrypts a change's payload, a person key encrypts that person's personal fields inside the payload, and the member key signs the change](0003-which-key-wraps-which.svg)

### The member key

A member is one device or one agent: a laptop, a phone, a database in a browser, an agent process, a cloud function. Each member creates its own member key the first time it opens a database. The member key is two keys:

- an **Ed25519 signing key**, which signs every change and every membership entry the member writes;
- an **X25519 key-agreement key**, to which other members wrap space keys.

Both public halves form the member's public identity. Its **member id** is the SHA-256 hash of the two public keys, with a fixed context string in front (`"nocentraldb/member-id"`), and that id is what the relay, the member list and the SDK show. The private halves never leave the member. A lost or stolen device is handled by removing its member key from every space (see [Removing a member and rotating the space key](#removing-a-member-and-rotating-the-space-key)).

We use two keys instead of converting the Ed25519 key into an X25519 key. Converting is possible, but it uses one secret in two protocols, and the analyses that show it safe are narrower than the ones for separate keys.

**Where it lives.** The SDK keeps the private halves in the platform keystore (see [How the SDK hides keys](#how-the-sdk-hides-keys)). A headless agent, in a container or on a server, often has no keystore. Such an agent names a key file instead, with the Rust SDK's `key_file` option ([RFC 0009, "The Rust SDK"](0009-sdk-api.md#the-rust-sdk)), and the SDK keeps the member key there, readable only by the user the agent runs as. Only its file permissions protect it: whoever reads the file, or a backup of it, holds the member key. This works the same for a desktop app, a server and an agent in a container, and only an app that asks for a key file gets one, with its limit stated. Two other places were not taken: the platform's app data directory, found from an app id, with the same keystore, which suits apps but rarely servers and agents; and keeping the key in memory only until the keystore is built, which keeps no native data at all.

Where no keystore is reachable and no key file is named, the SDK does not open the database: opening fails with the error `keyStoreUnavailable`, whose message names the key-file option, and the SDK never falls back to a key file the app did not choose. The developer learns what to do, and a key reaches disk only in a file the app chose. A key file in the database's directory, made without being asked, was not taken: a key on disk that nobody chose is the risk the rule above avoids. Nor was `storageFailed`, the code of any other storage failure ([RFC 0009, "Errors"](0009-sdk-api.md#errors)): it does not tell the developer what to do.

**Which builds open the entry on macOS.** On macOS the keystore entry is an item of the user's login keychain, and macOS lets a program read it only if the item admits that program. A later build opens the entry an earlier build wrote when it keeps the app's code-signing identifier and satisfies the earlier build's designated requirement, and both are signed with an Apple-issued identity of the same team. For Developer ID, that is any build with the same identifier signed by the same team, across certificate renewals. A build whose signature does not satisfy that requirement, such as one signed with another developer's Apple Development identity, or a Developer ID build after an Apple Development build, is a build macOS keeps out, and so is a build with another identifier or of another team. A signed update of an app keeps its keys with no entitlement, for an app bundle as for a plain command-line program, which must then be signed with a fixed identifier (`codesign -i`). The SDK updates an existing entry in place and never deletes it to write it anew, which would hand the entry to the build that wrote it last. Entries that builds before this rule wrote are the same items and follow it: the build that wrote one opens it as before, and a build that macOS keeps out gets `keyStoreAccessDenied` unless the person admits it (below). The data protection keychain, which the team's apps would share through an entitlement, was not taken: that entitlement only a provisioning profile grants, so every app would have to ship one, and a plain command-line program cannot.

**Development builds.** A build that is unsigned, signed ad hoc or signed with an identity that is not Apple-issued shares its entry with no other build: macOS ties such an entry to that one build, so the next build, even of the same source, is kept out. The linker signs every build ad hoc on Apple Silicon; on Intel, builds are unsigned. An app under development therefore meets this after each rebuild: where macOS can show a prompt, it asks for the keychain password before it admits the new build, and where it cannot, or the person denies or cancels the prompt, opening fails with `keyStoreAccessDenied`. Naming a key file while developing avoids both.

**How it is tested.** A test on a macOS runner signs builds with different identities, self-signed, and leaves one unsigned, and shows that a build macOS keeps out gets `keyStoreAccessDenied`, and that a locked keychain gets `keyStoreUnavailable`. That a later build of the same team opens the entry, and that a build the person allows in Keychain Access opens it, is checked by hand once before the beta, with a signed build of a real app; CI holds no Apple signing certificate.

**A build the keystore keeps out.** Which error opening returns follows what the keystore reports:

- **`keyStoreAccessDenied`** when the keychain reports itself unlocked, the item for the database's path exists, and reading it is refused: no prompt can be shown, or the person denies or cancels it. A key file would not help, and the developer needs another step.
- **`keyStoreUnavailable`** when the keychain is locked and cannot be unlocked, or cannot be reached.
- **As before** when no item exists, or the item does not read as a key record: new keys for a new database, `storageFailed` for an existing one.

Of the keystores the SDK reaches today, only the macOS keychain refuses an entry to a program. On Windows and Linux the SDK does not return `keyStoreAccessDenied`, and their keystores behave as before; the keystores of iOS and Android get their rule when they are built.

The message of `keyStoreAccessDenied` names the database's path and the keychain item, the service `nocentraldb` with the database directory's canonical path as its account, and never the entry's bytes or a key. It says what to do. The person allows this build in Keychain Access, which keeps everything. Or the app moves to a new path and pairs the device again ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)); moving to a new path is a new device: changes the relay had not confirmed stay in the old copy, and a space this device was the only member of cannot be read from the new one. An account whose only device this is comes back with its recovery code ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)), and the old device stays a member until it is removed ([RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device)). The SDK never deletes or replaces a refused entry: it holds the only copy of that member key. Deleting such a database fails with `keyStoreAccessDenied` too, and nothing is deleted ([RFC 0009, "Deleting a database"](0009-sdk-api.md#deleting-a-database)).

**The key record.** The keystore entry and the key file hold the same **key record**, the same in the keystore and in a key file. It starts with the 16 ASCII bytes `nocentraldb-keys` and a format byte. **Format 2** (2026-11-12, NOC-285) holds the member key, the account state of the database and, until the person stored it, the recovery code ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)):

| Offset | Length | Field | Bytes |
| --- | --- | --- | --- |
| 0 | 16 | magic | the ASCII bytes `nocentraldb-keys` |
| 16 | 1 | format | `2` |
| 17 | 32 | member signing secret | the member key's Ed25519 secret |
| 49 | 32 | member agreement secret | the member key's X25519 secret |
| 81 | 1 | account | `0`: no account yet, a database opened for pairing that has not completed it, or none ever, a sub-agent's database (2026-11-15, NOC-320); `1`: the database holds the account key; `2`: an agent, which holds only its certificate |
| then | 136 | with account `1` | the account secret (32), the recovery key (32), the account key statement's number (8, big-endian) and its signature (64) |
| then | 200 | with account `2` | the account key (32), the certificate signature (64), the recovery key (32), the statement's number (8, big-endian) and its signature (64) |
| then | 1 | code | `0`, or `1` and the recovery code's 16 bytes, which the record keeps until the person confirmed they stored the code |

A record is 83 bytes waiting to be paired, 219 with the account key, or 235 while it also holds the code, and 283 for an agent. With the account key, the member's certificate is signed again from the account secret when it is needed, since an Ed25519 signature is deterministic; the statement's account key is the account secret's public key, and an agent's is the account key it holds. **Format 1**, 113 bytes, is the format byte `1` and the member signing secret, the member key-agreement secret and the account secret, 32 bytes each, from before accounts were built. The SDK still reads it and writes the record again as format 2 on the next open, with a recovery code and statement number 1 for the account key it holds ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)). It reads no other format. `docs/rfc/vectors/0003/` holds a record of each state, written by `key_record.py`. The text and the format byte let a later version tell its own records apart. Fixed bytes fit one buffer whole, and the SDK holds the record in memory only in a buffer it wipes when it drops it. A canonical CBOR map, the project's encoding (RFC 0002), was not taken, because the core's CBOR values copy the secrets into memory that is never wiped; nor were the raw 96 bytes of the three secrets with no text and no format, which are shorter but leave nothing a later version could change without a guess. The SDK creates a key file only when none exists, with mode 0600 on Unix, so only the user the agent runs as can read or write it; it does not check the file's permissions when it reads it, and on Windows the file takes the directory's default access. [RFC 0009, "The Rust SDK"](0009-sdk-api.md#the-rust-sdk) names the keystore entry that holds the record.

**In the browser.** A web page reaches no platform keystore, so the SDK keeps the key record in IndexedDB, sealed under a key the page cannot read. Each SDK database has its own IndexedDB database, `nocentraldb/<name>`, named after the database (`default` unless the app names another), with one object store `keys` that holds two records. Under `wrapping-key` sits a non-extractable AES-GCM-256 WebCrypto key, made with `generateKey` for encrypt and decrypt and stored as the `CryptoKey` object itself. Under `key-record` sits the key record sealed with AES-GCM under that key: a 12-byte random IV, then the ciphertext of the key record and the 16-byte tag, 28 bytes more than the record. Its associated data is `"nocentraldb/browser-key-record"` followed by the database name in UTF-8, so the records of one database do not open as another's. An open that finds neither record draws new keys and keeps both in one transaction. One that finds only one of them, or a record that does not open to a key record of this format, fails with `storageFailed` and never draws new keys over it, since new keys would open none of the database's spaces. The record never reaches the app, but WebCrypto hands the opened record to the JavaScript engine before the SDK copies it into its own memory and zeroes the engine's copy: for a moment it sits in the JavaScript engine's memory, so "no key bytes reach JavaScript" holds for the app, not for the engine. In v1 no passkey unlocks the wrapping key (2026-11-11, NOC-210). A passkey's PRF output as the wrapping key's source was not taken for v1: it is stronger at rest, but it needs a user gesture on every open. Nor was WebCrypto's `wrapKey`, which wraps only WebCrypto keys, and the core's keys are not.

**Authenticating to the relay.** The signing key also authenticates the member to the relay. The relay sends a fresh random challenge, and the member signs `H("nocentraldb/relay-auth" || relay id || nonce)`, so that one relay cannot replay the answer against another. Every signature a member key makes signs either a canonical CBOR header (RFC 0002), whose first byte marks a CBOR map, or a message that starts with a `"nocentraldb/..."` context string, whose first byte is a letter; one can never be read as the other, so a signed challenge can never pass as a signed change. A third, separate key per member only for relay authentication, certified by the account key, was not taken: the context string already keeps the two uses apart, the relay must know the signing key anyway to verify changes, and a third key adds a certificate and a rotation without protecting anything more.

An agent is a member like any device. It has its own member key, it appears in the member list, and it is marked as an agent in the certificate its account issues (see the next section). A cloud agent or a cloud function that must read content joins the same way, as GENESIS.md requires: there is no hidden reader.

### The account key

A person has one account and usually several members: a laptop, a phone, the agents that run for them. The **account key** is an Ed25519 signing key that ties them together. It signs a short **member certificate** for each of the account's member keys: "member id M belongs to account A, as a device" or "as an agent". A sub-agent's certificate is signed by its parent agent instead, which never holds the account key (see [Member certificate](#member-certificate)). Other members check these certificates before they accept a new member in a space, so that "Alice's agent" is provably Alice's.

The account key also signs what must come from a person rather than a device, above all the second account's sign-off of an irreversible work order such as an erasure (GENESIS.md, "Work orders for clean-ups"). And it signs bytes an app chooses, under a context the app names, so that the app can prove to anyone who knows the account's identity that it acts for that account ([Account signature](#account-signature)).

**Where it lives.** The account key is created on the person's first device and lives on every device of the account. A second device receives it, wrapped to the new device's member key, after the person confirms the pairing on a device that already holds it ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)). This is the simplest for people to use in v1. Keeping it only on designated admin devices was not taken; it can come later as an option for organisations. An account key derived from a passkey was not taken either.

**The recovery key and the recovery code.** The account's identity is not the account key but a **recovery key**, which no device keeps ([RFC 0010, "The account's identity"](0010-accounts.md#the-accounts-identity)). It derives from the **recovery code**, twelve words the person writes down when the account is created ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)), and it signs an **account key statement** that names the current account key and a number. Every member certificate carries that statement. A lost device carries the account key away, so the person answers it with the recovery code: the SDK derives the recovery key, draws a new account key and signs a statement with the next number, and the account's fingerprint, which is the recovery key's, stays the same. The bytes are in [Recovery key](#recovery-key), [Account key statement](#account-key-statement) and [Account fingerprint](#account-fingerprint).

**Before RFC 0010 was built,** each database drew its own account key once, on its first open, and kept it next to the member key, in the same keystore or key file. It certified its own member as a device, or as an agent when the app opened the database with the Rust SDK's `agent()` option ([RFC 0009, "The Rust SDK"](0009-sdk-api.md#the-rust-sdk)). A person's devices were then unrelated accounts: an admin who adds a second device of the same person compares its fingerprint, as for any account new to it. A genesis carries its creator's certificate for good, so accounts must accept the members certified this way; [RFC 0010, "Linking accounts drawn per database"](0010-accounts.md#linking-accounts-drawn-per-database) does it. Two other ways were not taken: the app passes the account key, which puts a key in the app's hands and which principle 5 rules out; and no space can be created until accounts are built, which blocks every space.

An organisation that runs agents does so under an account, so every agent traces back to an account that answers for it.

### The space key

A space is the unit of sharing, membership and keys (RFC 0001). Each space has a **space key**: 32 random bytes from the operating system's random number generator. It has **generations**. Generation 1 is created with the space, and every rotation creates a new one. A generation is named by an id no member can choose: a 16-bit ordinal, one more than the highest of its previous generations, and a 48-bit tag derived from the space, the rotation's author and its previous generations, so two concurrent rotations never name the same generation ([RFC 0008, "Generation ids"](0008-membership.md#generation-ids)).

Members never use the space key directly. They derive one subkey per purpose with HKDF-SHA256, with a label for the purpose and the space id, generation and suite in the context. The first purpose is the content key that encrypts changes. Separate subkeys keep one purpose's use from weakening another's.

Each member receives the current generation in a **key envelope**: the generation's key, encrypted with HPKE to that member's X25519 key, and signed by the member who wrote it. Each generation also stores the keys of its previous generations, encrypted under the new generation (a **key chain**), so a member that holds the current generation can read the space's whole history without an envelope for every old generation. After concurrent rotations, a generation can have more than one previous generation.

### The person key

The schema marks personal fields and ties each one to a person (RFC 0001, "Personal fields"). The person need not be a member; it is usually a customer, a patient or an employee the data is about. A person is identified across spaces by its **person id**, as [RFC 0005, "Identifying the person"](0005-schema-and-model-lock.md#identifying-the-person) defines it: 128 random bits, kept on the person's objects inside the encrypted payload. Members map a person id to that person's person-key id in each space. The relay never sees the person id. Its person-key store is keyed by the person-key id, which is random per space, so the relay cannot link one person across spaces. Where RFC 0005 says the person-key store works by person id, this RFC reads it as the members' mapping, not the relay's key.

For each person and each space that holds that person's data, the SDK creates a **person key**: 32 random bytes. There is one key per person id per space, because a space's members never need a key that also opens the person's data in other spaces; an erasure finds the person's keys by person id and shreds them in every space of the performing member's database where that member may write (2026-11-15, NOC-326). One key per person across all spaces, distributed into each space, was not taken.

The person key encrypts the person's personal fields inside the change, before the change as a whole is encrypted with the space key. Unlike everything else in a space, the person key does not live in the append-only log, because a log entry cannot be destroyed. It lives in the space's **person-key store**: one record per person, wrapped under the current space key generation ([Person-key record](#person-key-record)), held by the relay as an opaque record that can be deleted. A member holds the person keys of its spaces in memory only: its SDK fetches the space's records from the relay again on every connection and writes no person key to the device, so an erasure has no copy on a member's disk to reach. Keeping them in the platform keystore was not taken: it would leave a copy on every device that a shred must reach, for a fetch the member needs on every connection anyway; the owner decided this on NOC-222 (2026-11-11). Destroying the key is the erasure; see [Shredding a person's key](#shredding-a-persons-key).

The relay holds the wrapped records so that a new member, a cloud agent included, can open personal fields while no other member is online. It adds no reader the design does not already have (see the limits of shredding). It serves no member the record of an erased person, also not while the erasure is provisional and the record is kept for a take-back, so a member that joins or is added back in that time does not get the key from it ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)). A member added back that held the key before its removal keeps its own copy, as every member does until a finalize. Keeping person keys from the relay, so that members hand them to each other directly, was not taken: a new member would wait for another member to come online.

The relay cannot check what a record contains, so the store must not let any one member swap a key or erase one on its own. Three rules hold it together:

- **The log names every person key.** When a member creates a person key, it writes a **person-key entry**, a control change, with the person-key id (16 random bytes, never derived from who the person is), a commitment to the key: `H("nocentraldb/person-key-commit" || space id || person-key id || key)`, and the generation and SHA-256 hash of the record it stores, so that the relay accepts a record only with its entry. Every re-wrap of the record writes a further person-key entry that repeats the commitment. The key is 32 random bytes, so the commitment reveals nothing about it, before or after a shred. RFC 0008 defines the entry's body ([RFC 0008, "Person-key entry"](0008-membership.md#person-key-entry)).
- **Every record is signed and checked against the log.** A record carries, outside the wrapping, the person-key id, the generation it is wrapped under and the member id of its writer, and the writer signs it with its member key, over the bytes [Person-key record](#person-key-record) gives. The relay accepts a record only when its uploader is a current member, only for a person-key id that a person-key entry names and no shred entry has destroyed, and only for the same generation as the one it holds or a generation that descends from it in RFC 0008's generation graph. The writer whose signature the record carries may be a member who has since left: a re-wrap written before a removal stays valid, and a removal does not strand a key ([RFC 0007, "Keys and the person-key store"](0007-relay.md#keys-and-the-person-key-store)). A member accepts a record only if the signature verifies and the unwrapped key matches the commitment in the log. A record that fails is ignored, the SDK reports its writer, and any member that still holds the key writes a correct record again.
- **Only a shred entry deletes.** The relay deletes a record only for a valid shred entry: written by a member with the right to perform an erasure, and signed off by the account key of a second account, one that holds an admin member in the space and is not the performing member's account. It deletes the record as soon as it accepts the shred, since no later change can reject an accepted shred ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)). No other request deletes a record.

So a member cannot swap a person key without every other member noticing, and cannot erase one without a second account. A member that overwrites a record with garbage can make the key unavailable to new members until another member repairs it, and the signature on the record names it. It cannot make the other members delete their copies; only a shred entry does that.

Two simpler stores were not taken. Unsigned records that any member may overwrite or delete, as an opaque store, would let one member swap a key or erase it without a sign-off. Person keys only inside control changes in the log, wrapped per member, would put the key in the append-only log, where a shred can no longer destroy it.

### The file key

A stored file is a file of up to 1 GiB whose bytes sit in the space's file store at the relay, beside the log, not in it ([RFC 0022, "How a stored file is sealed"](0022-files-and-images.md#how-a-stored-file-is-sealed)). The member that adds it draws a **file key**: 32 random bytes from the operating system, as it draws a person key. The file key seals that one file and nothing else, through a subkey ([Sealed file](#sealed-file)). It travels in the file's **reference**, the value of the file's field, inside the change's sealed payload, as every value does ([RFC 0004, "Stored files"](0004-merge-rules-basic-types.md#stored-files)); the relay never holds it.

A key of its own for each file keeps the file apart from the space key's generations: rotating the space key does not touch it, a move carries the file to another space without sealing it again ([RFC 0016, "Its files"](0016-moving-an-object.md#its-files)), and a personal file goes with its person, since the person key seals its reference ([Shredding a person's key](#shredding-a-persons-key)). A member removed from a space keeps the keys of the files whose references it received, as it keeps every change it received ([Removing a member and rotating the space key](#removing-a-member-and-rotating-the-space-key)).

## Primitives

The table names each primitive's construction and crate, the audits it has had and whether the crate builds for `wasm32-unknown-unknown`. The space-key backup adds two, Argon2id and X-Wing ([Not post-quantum in v1](#not-post-quantum-in-v1)). X-Wing's IETF specification is not final yet, and CI is still to confirm that its pure-Rust crates build for `wasm32-unknown-unknown`. The implementation pins every version, and the pin check in `pnpm gates` keeps them pinned. For content encryption and subkey derivation the versions are `chacha20poly1305 =0.11.0` and `hkdf =0.13.0`, with the same `sha2 =0.11.1` that computes change ids. The ChaCha20-Poly1305 cipher core the 2020 NCC Group review covered has not changed since, and security fixes land only in the current line; the pinned versions themselves have no audit of their own. The older line the review covered, `chacha20poly1305 0.10.1` and `hkdf 0.12`, was not taken: it is no longer maintained and brings a second `sha2`. Nor was libsodium through bindings, for the reason given for sealed boxes below.

| Purpose | Construction | Crate | Audit | `wasm32-unknown-unknown` |
| --- | --- | --- | --- | --- |
| Signatures | Ed25519 (RFC 8032), strict verification | `ed25519-dalek` 2.x on `curve25519-dalek` 4.x | Quarkslab, 2019: in-depth on `curve25519-dalek`, a lighter look at `ed25519-dalek` and `x25519-dalek`; only minor findings | Yes, pure Rust; the backend is chosen automatically |
| Key agreement and key wrapping | HPKE (RFC 9180), base mode, suite DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305 | `hpke`, on `x25519-dalek` | No paid audit known to its authors; Cloudflare reviewed version 0.8 | Yes, pure Rust, `no_std` |
| Content encryption | XChaCha20-Poly1305: ChaCha20-Poly1305 (RFC 8439) with a 192-bit nonce through HChaCha20 | `chacha20poly1305` (RustCrypto) | NCC Group, 2020: no significant findings | Yes, pure Rust |
| Subkey derivation | HKDF (RFC 5869) with SHA-256 | `hkdf`, `sha2` (RustCrypto) | No dedicated audit we know of; HKDF-SHA256 is also inside the HPKE suite above | Yes, pure Rust |
| Hash H, for member ids and change ids | SHA-256 (FIPS 180-4), 32-byte output, always with a context string in front of the input | `sha2` (RustCrypto) | No dedicated audit we know of | Yes, pure Rust |
| Key derivation from the recovery code, for the space-key backup | Argon2id (RFC 9106), t = 3, p = 4, m = 64 MiB, RFC 9106's second setting | `argon2` (RustCrypto) | None we know of | Yes |
| Sealing the space-key backup | HPKE (RFC 9180), base mode, suite X-Wing (X25519 + ML-KEM-768), HKDF-SHA256, ChaCha20-Poly1305 | `hpke` with its `mlkem` feature, on RustCrypto's `x-wing` and `ml-kem` | None we know of for `x-wing` and `ml-kem`; `hpke` as above | Pure Rust, no C code; CI is still to confirm the build |
| Randomness | The operating system's generator; `crypto.getRandomValues` in the browser | `getrandom`, with its `wasm_js` backend in the browser | Not applicable: it calls the platform | Yes, through the `wasm_js` backend |
| Secret hygiene | Wipe key bytes from memory when dropped | `zeroize` | Not applicable | Yes |

Why each, and what was not taken:

- **Ed25519** is deterministic, so a signature never depends on the quality of a random number at signing time, and it behaves the same on every platform; the platform keystore still protects the key at rest. We verify with `verify_strict`, which rejects the malleable and small-order encodings that differ between implementations; every member must accept exactly the same signatures, or the copies diverge. Two advisories touched these crates since the audit: RUSTSEC-2022-0093 (a signing oracle when a caller passes a mismatched public key, fixed in `ed25519-dalek` 2.0 by an API that no longer allows it) and RUSTSEC-2024-0344 (timing variability in scalar subtraction, fixed in `curve25519-dalek` 4.1.3). The pinned versions must include both fixes. **ECDSA on P-256** was not taken. It is the only curve that Apple's Secure Enclave, Android's hardware keystore and WebCrypto's oldest APIs all hold in hardware, but it needs a good random number for every signature, its implementations have a long history of nonce bugs, and Ed25519 in software keystores gives one behaviour on every platform.
- **HPKE** is the IETF standard for encrypting to a public key, and it is the building block MLS uses. We use base mode and authenticate the sender with an Ed25519 signature on the whole envelope, instead of HPKE's auth mode, so that one signature scheme authenticates everything a member writes. The `info` input binds the envelope to the space id, the generation id and the recipient's member id (see [Formats of what keys sign and derive](#formats-of-what-keys-sign-and-derive)). The `hpke` crate has no paid audit, so we run the RFC 9180 test vectors in CI, and a paid audit of our combination before 1.0 is part of the decision; the same without the audit was not taken. Two other implementations were not taken. **`hpke-rs`** (Cryspen) has no clean audit record either; a 2026 paper reported bugs in it and its `libcrux` backend, which Cryspen says it fixed. It is a comparable choice with a larger dependency tree. **libsodium's sealed boxes** are audited, but libsodium is C, building it for `wasm32-unknown-unknown` alongside the Rust core is awkward, and sealed boxes are not an IETF standard.
- **XChaCha20-Poly1305** takes a 192-bit nonce, so every member can pick a random nonce for every change without coordinating, and collisions are negligible however many members write under one key. It runs fast in software, which matters in WebAssembly, where there is no hardware AES. XChaCha is specified in an IRTF draft, not an RFC; it is HChaCha20 in front of the RFC 8439 construction and has been deployed in libsodium for years. **AES-256-GCM** was not taken: its 96-bit nonce allows only about 2³² random nonces per key before collisions become a real risk, which many writers per space can reach, and in WebAssembly it runs in slower, bitsliced software. **ChaCha20-Poly1305 with a 96-bit nonce** has the same nonce problem.
- **SHA-256** is the one hash function H of suite 1, and it stays the hash for change ids and member ids in every later suite. A client that does not know a newer suite must still identify, deduplicate and attribute its changes, so RFC 0002's frame and change ids, and the member ids in the header, always use SHA-256; changing that hash would take a new frame version, not a new suite. Only the other primitives (signatures, key agreement, content encryption, subkey derivation) can change per suite. HKDF-SHA256 derives subkeys, and plain SHA-256 computes member ids here and change ids in RFC 0002. Each use puts its own context string in front of the input, so a hash computed for one purpose can never be mistaken for one computed for another. HKDF-SHA256 already sits inside the HPKE suite, so we add no second hash function: **BLAKE3 or SHA-3** for derivation would gain nothing over it.
- **Argon2id** derives the space-key backup's key from the recovery code ([Space-key backup](#space-key-backup)). The recovery key derives with HKDF alone, because the relay holds no ciphertext under it; the backups are such ciphertext, at the relay and in its backups. Against them the code's 128 random bits are the bound, and Argon2id adds a constant factor on top. It is memory-hard, and RFC 9106's second setting is the one for devices with little memory, so it runs on a phone and in a browser's WebAssembly. RFC 9106's first setting, 2 GiB with t = 1, was not taken: too much memory for phones and browsers. Nor was HKDF alone, which is not memory-hard. The `argon2` crate has no audit we know of, and it was accepted with that.
- **X-Wing** is the KEM of the one hybrid seal, the space-key backup's: X25519 combined with ML-KEM-768 as the IETF's CFRG specifies it, inside the HPKE construction the key envelope uses, with the key envelope's KDF and AEAD. An X-Wing private key is a 32-byte seed, so the backup key's private half derives from the recovery code and nothing else is stored. Two limits come with it: X-Wing's specification is not final yet, so a later version of it could change the bytes, and backups would then need a new format and a re-seal; and neither `x-wing` nor `ml-kem` has an audit that we know of. ML-KEM-768 alone was not taken: it is not hybrid, and if it turned out weak nothing would be left. Nor was `hpke-rs` with `libcrux`, a second HPKE implementation beside the one in use, whose path to WebAssembly is less proven, nor a combiner of X25519 and ML-KEM of our own, which is what X-Wing already specifies.
- **Two member keys, not one.** Converting Ed25519 keys to X25519 instead of keeping two keys was not taken: one secret in two protocols, see [The member key](#the-member-key).
- **The platform's own crypto** (WebCrypto, CryptoKit, Android Keystore) for the core's operations was not taken: the behaviour would then fork by platform, which principle 7 forbids. The platform keystores still protect our keys at rest (see [How the SDK hides keys](#how-the-sdk-hides-keys)).

Every ciphertext names exactly one key: the space, the generation, or the person key by id. ChaCha20-Poly1305 does not commit to its key, so a malicious member could build a ciphertext that decrypts under two different keys; because the key is named and covered by the signature, every member that holds the right key uses it and reads the same plaintext. A member can still hold more than one key for one generation, when a key envelope to it holds a wrong key ([RFC 0008, "What the fold may read"](0008-membership.md#what-the-fold-may-read)). It keeps each, so which key it reads with does not depend on which envelope arrived last (2026-11-20, NOC-389). It tries them only on the generation's own control change: the genesis's sealed `model.id` for the first generation, the key chain entry for a later one. The one key that change opens under is the generation's key, and the member opens every sealed change with that key alone, so it reads what every member that holds only the right key reads. Until that change arrives, the generation has no key on that member. A change that opens under two keys confirms none. Two other options were not taken. Trying every key on each sealed change and counting the one that opens it would let a member read a change sealed under a wrong key that others reject. Keeping only the envelope with the lowest change id is order-independent too, but a wrong envelope with a lower id would still keep a member from reading the generation.

Each space records a **suite id** that names this set of primitives. RFC 0002 carries it in every change's header. A future suite, for example a post-quantum one, is then a new suite id for new spaces or new generations, not a format break.

### Not post-quantum in v1

v1 ships X25519 for key agreement, and a suite id is reserved for a hybrid suite later. X25519 does not resist a future quantum computer: someone who records ciphertext today, the relay's operators included, could read it once such a computer exists. The documentation says so plainly. A hybrid X25519 + ML-KEM key agreement for the key envelopes from v1 was not taken, because the Rust implementations of ML-KEM are young.

The space-key backup's seal is the one hybrid seal ([RFC 0010, "Backing up a space's keys"](0010-accounts.md#backing-up-a-spaces-keys)). Backups sit at the relay and in its backups for years, and they had no format yet, so they take hybrid wrapping from the start: each backed-up space key is sealed with HPKE and X-Wing ([Space-key backup](#space-key-backup)). It replaces X25519 in this seal only. The key envelopes stay on the v1 suite, and the suite id reserved for a hybrid suite is not used up by the backup. A backed-up space's key envelopes and changes stay as v1 seals them.

## How a member signs and encrypts a change

RFC 0002 defines the bytes: its header carries the suite id, the space key generation, the author's member id and the author sequence, and each personal field carries its person-key id. This RFC defines the order and what each step covers:

1. **Personal fields first.** For each personal field, the SDK encrypts the value with a subkey of the person's key (XChaCha20-Poly1305, random nonce). The associated data binds the space id, the object id, the field, by its collection and name, and the person-key id, so a ciphertext cannot be moved to another field or another person. The exact bytes are in [Personal value](#personal-value).
2. **The change next.** The SDK encrypts the whole change payload, personal-field ciphertexts included, with the content key of the current space key generation. The associated data is every header field except the payload itself: the space id, the author's member id, the author sequence, the key generation, the kind, the header format and the suite id. A payload therefore cannot be moved to another space, author, sequence number, generation or kind, even by a member that re-signs it. Binding the whole header costs nothing, because every one of these fields is known before the payload is encrypted. The exact bytes of the content key, the nonce, the associated data and the padding are in [Sealed payload](#sealed-payload).
3. **Then the signature.** The author signs the header, which contains the ciphertext, with its Ed25519 key. This is encrypt-then-sign: the relay can verify the signature without decrypting anything, and the signature stays valid after a person key is destroyed, because it covers ciphertext, not plaintext. That is what keeps the audit trail intact after an erasure (RFC 0001, "Shred and audit").

A member receiving a change checks the signature, checks that the author was a member when the change was written, then decrypts. A change that fails any check is kept, not dropped silently (principle 3): it is rejected, as [RFC 0002, "Rejected changes"](0002-change-and-log-format.md#rejected-changes) defines it, with a reason, and checked again when a control change arrives that could make it valid.

## Sharing a space key with a new member

A member with the right to add members ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)) adds a new member like this:

1. It obtains the new member's public identity: its member id, its two public keys and its member certificate. The SDK takes it from an [invitation](#invitation) the new member sent, never from a developer typing key bytes.
2. It checks the member certificate against the account it expects. If the account is new to it, the SDK shows the account's fingerprint, so a person can compare it once, the way messaging apps compare safety numbers ([Account fingerprint](#account-fingerprint)).
3. It writes a **membership entry**, a control change, that adds the member id to the space.
4. It writes a **key envelope** for the new member, also a control change: the current space key generation, wrapped with HPKE to the new member's X25519 key, signed by the adding member.
5. The new member downloads the space's log, opens its envelope, walks the key chain back to generation 1 and decrypts the whole history. It also opens the person-key store.

The relay sees the membership entry and that one envelope exists for the new member id. It cannot open the envelope. Adding a member costs one envelope.

A new member reads the whole history, because every member holds the full copy (RFC 0001). Letting a space start a new member only from the generation it joins was not taken for v1; it can come later as an option for spaces that ask for it.

## Removing a member and rotating the space key

Removing a member works like this:

1. A member with the right to remove writes a **membership entry**, a control change, that removes the member id. The entry names a cutoff: the highest author sequence of the removed member that the remover held. The relay refuses the removed member's changes above the cutoff and stops serving it the space ([RFC 0008, "The cutoff"](0008-membership.md#the-cutoff)).
2. The same member creates the next space key generation, writes a key envelope for every remaining member, and adds the **key chain entry** that encrypts the previous generation under the new one; the envelopes and the key chain entry are control changes too. Removing a member costs one envelope per remaining member.
3. It re-wraps every record in the person-key store under the new generation and deletes the old wraps, so a removed member that kept an old generation and later gets a copy of the relay's data still cannot open the person keys. It leaves out the person key of an erased person: once a person's key is shredded, nobody may recognize that person again, so a rotation never passes that key to a new generation, also not while the erasure is provisional and the key still exists ([Shredding a person's key](#shredding-a-persons-key)). After a take-back the person is no longer erased: the device that takes the erasure back re-wraps the key under the current generation, and every later rotation re-wraps it like any other.
4. Every member that sees the new generation writes with it from then on.

This is **eager rotation**: the space key rotates as part of the removal, because a removed member must not read anything written after its removal, even if nobody writes for a while. Rotating lazily, on the next write after a removal, was not taken.

**What rotation does not do.** A removed member keeps the copy it already holds: every change, every space key generation, every person key and every file key it received before the removal. The relay no longer lets it load the space's stored files, but if it obtains a copy of the relay's bucket, it can open the files whose references it received. Rotation only keeps it from reading what is written afterwards. If you revoke access to a laptop or an agent that held a copy, assume that copy is still readable by whoever holds the laptop (principle 4). Two more limits follow from island mode:

- A member that has not seen the removal yet, because it is offline or on an island, keeps writing under the old generation. The removed member can read those changes, if it can get them, until that member catches up. Every change names its generation, so the members can see which changes were written under an outdated key.
- Two members can rotate at the same time on two islands. Both new generations are valid, and every remaining member receives envelopes for both when the islands rejoin. RFC 0008 decides which generation members then write with, and how the space leaves a generation that a removed member may hold. Every generation has an id that no member can choose, and every copy picks the same current generation. A generation is **exposed** when anyone who may hold it, through any envelope written for it, is no longer a member. When the current generation is exposed, the SDK of an admin device writes a **merge rotation** that lists every concurrent generation as previous and wraps the new key only to current members ([RFC 0008, "Two removals that rotate the key at once"](0008-membership.md#two-removals-that-rotate-the-key-at-once)). Until that merge rotation lands, members may write under a generation a removed member holds, and the SDK reports it (principle 4).

A lost or stolen device is removed the same way, from every space its member key belongs to; the SDK offers this as one action on the account ([RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device)). That removal is the revocation: there is no separate signed statement that revokes a member certificate (see [Not defined here](#not-defined-here)).

## Sub-agents get an ad-hoc space

An agent that hands part of its task to a sub-agent does not share its own member key or its space keys (GENESIS.md, "Never give an agent more than its spaces"). Instead:

1. The parent agent creates an **ad-hoc space** with a fresh space key.
2. The sub-agent creates its own member key. The parent signs a member certificate for it with the parent's own signing key, marked as a sub-agent of the parent, so the chain of responsibility leads from the sub-agent through the parent to the account. The parent never holds the account key, so it cannot sign as the account.
3. The parent adds the sub-agent to the ad-hoc space and copies into it only the objects the task needs. The copies are new objects, encrypted under the ad-hoc space's key. The parent's SDK keeps, on the parent only, which object each copy came from, which is all the parent needs to write results back; the sub-agent never learns the source's id ([RFC 0009, "Sub-agents and ad-hoc spaces"](0009-sdk-api.md#sub-agents-and-ad-hoc-spaces)).
4. The sub-agent works in the ad-hoc space. The parent, also a member, reads the results and writes what it accepts back into the original space under its own member key.
5. When the task ends, the parent deletes the ad-hoc space and its key, and the sub-agent's member key is discarded. For a local ad-hoc space this is a local deletion and needs no format. Deleting a space that reached the relay, for every member and at the relay, is not defined yet (see [Not defined here](#not-defined-here)).

An ad-hoc space syncs through the relay like any other. One that stays local, never reaching the relay, when the parent and the sub-agent run on the same machine comes later: no RFC says yet how changes travel between two databases on one machine (2026-11-15, NOC-320).

**Personal fields** are not copied unless the parent asks explicitly, because a sub-agent gets the least it needs. When the parent does ask, the ad-hoc space gets a person key of its own for the person, and the copy keeps the person id, so that an erasure, which finds a person's keys by person id, still reaches the copy (2026-11-15, NOC-320). Two options were not taken: the same person key, or the same person-key id, in both spaces, since one key per person per space, with an id random per space, keeps the relay from linking a person across spaces; and a person key always shared into the ad-hoc space, even when the parent did not ask. Personal copies are not built in 0.1, so the parent cannot ask for them yet.

**What it does not do.** The ad-hoc space limits what the sub-agent can decrypt. It does not stop a sub-agent that runs as the same operating-system user from reading the parent's keystore on disk. For a real boundary, the sub-agent must run in a sandbox, container or separate user that cannot reach the parent's keystore. The SDK says so where it creates the space.

## Shredding a person's key

An erasure is a work order (RFC 0001, "Work orders"): one member performs it, and a second account, one that holds an admin member in the space and is not the performer's ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)), signs it off with its account key, because an erasure cannot be undone. In a space where every member that may write belongs to the performer's account, whatever readers of other accounts it holds, that account signs off its own erasure, which stays provisional for 7 days and can be taken back until an erasure decision finalizes it; the steps below then wait for that decision ([RFC 0008, "A provisional erasure in a space with one account"](0008-membership.md#a-provisional-erasure-in-a-space-with-one-account); 2026-11-11, NOC-230). Then:

1. The performing member writes a **shred entry**, a control change, to the log: "person key P in this space is destroyed". It contains the key's id, never the key.
2. The relay checks the shred entry's signature and the second account's sign-off, appends it, and deletes the person-key record from its store as soon as it accepts the shred. A shred's verdict reads only its causal past, so no later change can reject it, and a deleted record never has to come back (see [The person key](#the-person-key) and [RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)).
3. Every member that accepts the shred entry writes a "seen" acknowledgement at once, another control change, then deletes its local copy of the key and writes a "deleted" acknowledgement. The "deleted" acknowledgements are the evidence: the audit shows which members confirmed the shred and which never came back ([RFC 0001, "Where we want your advice"](0001-nocentraldb.md#where-we-want-your-advice), on erasure evidence). RFC 0008 defines both acknowledgements and why a shred is final when accepted ([RFC 0008, "Acknowledgement"](0008-membership.md#acknowledgement); [RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)).
4. From the shred entry on, the fold treats the person's personal fields as erased on every member, whether or not that member still holds the key. Computed fields and views therefore converge (principle 2): a member that has not deleted its copy yet does not compute a different state from the one that has.

A personal stored file's reference is a personal value, so the shred makes the file unreadable at once, on every member and in the relay's backups, which never held its file key ([RFC 0022, "Erasure"](0022-files-and-images.md#erasure)).

The person's fields stay in the log, in the archive and in old snapshots as ciphertext under a key that no longer exists. The signatures on those changes stay valid, because they cover the ciphertext, so the audit trail survives the erasure.

**What shredding does not reach.** It cannot make anyone forget a key they already held. Concretely:

- **Devices that never come back online** keep the person key and the data. Their acknowledgement never arrives, and the audit shows that.
- **A modified or compromised client** can ignore the shred entry and keep the key. Every member of the space could read the person's fields while the key existed; the design cannot take that back.
- **Copies made outside the database**, such as exports and screenshots, stay readable.
- **Personal data in unmarked free text** was never encrypted with the person key, so shredding does not touch it.
- **An agent running as that user on the user's device** can read what the user could read while the key existed.
- **The key goes when a member accepts the shred.** Each member destroys its copy as soon as it accepts the shred, and the relay deletes the record then; no later change can reject an accepted shred, not even a concurrent revocation of the performer, so the second account's sign-off is the whole defence. A device that is offline keeps the key until it comes back and syncs ([RFC 0008, "A shred is final when accepted"](0008-membership.md#a-shred-is-final-when-accepted)).
- **Backups of the relay** keep the wrapped person-key record until they expire. The relay and anyone who steals a backup cannot open it, because they hold no space key. A member of the space who also obtains such a backup could; that member could equally have kept the key while it was a member.
- **The first person-key entry chooses the key.** The first accepted person-key entry in the order creates the person key. A member earlier in the order can win with its own concurrent first entry and choose the key. Honest entries are then rejected as "commitment". This adds little, since every member already reads every personal field while the key exists, and a shred never protects against a member who copied the data.

Whether destroying a key counts as erasure is for each data protection officer to decide. This is a design, not legal advice.

## Formats of what keys sign and derive

[RFC 0002](0002-change-and-log-format.md) defines the bytes of a change, [RFC 0008](0008-membership.md) defines the control bodies that carry these structures, and [RFC 0007](0007-relay.md#space-key-backups) the relay messages that carry the space-key backup. This section defines what a recovery key, an account key or a member key signs inside them, what a space key derives and seals, and what the recovery code derives and the backup key seals for the space-key backup. It also defines what the account key derives, signs and seals for the account's pairing mailbox at the relay, which [RFC 0019](0019-pairing-through-the-relay.md) carries pairing through.

Every hash input below starts with a context string of its own, and every field after it has a fixed length, carries its length in front of it, or is canonical CBOR (RFC 0002), so no two inputs can be read as the same bytes. Ed25519 then signs the 32-byte hash. Ed25519 could sign the input directly; hashing it first keeps every signed message one length and matches RFC 0007's relay challenge.

### Sealed payload

A sealed change's payload, RFC 0002's header key 6, is encrypted under the content key of the header's generation, as [How a member signs and encrypts a change](#how-a-member-signs-and-encrypts-a-change) says. Its bytes are part of the wire format, and a wrong choice could only be fixed with a new suite:

- **The content key.** Content key = HKDF-SHA256(ikm = the space key of the header's generation, salt = none, info = `"nocentraldb/content-key"` ‖ space id (16 bytes) ‖ key generation (8 bytes, big-endian) ‖ suite id (8 bytes, big-endian)), 32 bytes. It has the same shape as the [key-chain subkey](#key-chain-subkey), and with fixed widths two different contexts never give the same bytes. The inputs as a canonical CBOR array in `info` were not taken, because they need an encoder for the derivation and a second shape of subkey; nor the space id as the HKDF salt, which splits the context over two inputs where every other subkey has none.
- **The nonce.** Each seal draws a random 24-byte nonce. Header key 6 holds the nonce, then the XChaCha20-Poly1305 ciphertext with its 16-byte tag: nonce ‖ ciphertext ‖ tag, libsodium's layout. A random nonce needs no stored state, which is why XChaCha was chosen. The nonce in a header key of its own was not taken: it costs a key and a rule for the associated data and gains nothing. Nor was a nonce derived from author and sequence, which repeats when a device is restored from a backup or reuses a sequence number, and then reveals both plaintexts.
- **The associated data.** The canonical CBOR encoding (RFC 0002) of the header map without key 6. Unknown header keys are included, so a header field added later is bound without anyone having to remember it. A fixed list of fields was not taken, because it leaves a later field unbound; nor was no associated data, relying on the signature alone, which loses the binding wherever the signature is checked apart from the decryption.
- **The padding.** The canonical encoding of the whole payload map, padding key 5 included, is a multiple of 256 bytes. The sealer picks the length of the zero bytes in key 5 so that it lands on the multiple. A payload already on a multiple gets no key 5. Key 5 costs at least 2 bytes, and one length (26 bytes short) cannot be reached either, so a payload 1 or 26 bytes short of a multiple pads to the multiple after. Readers ignore key 5, so the rule can change without a new format ([RFC 0002, "Padding"](0002-change-and-log-format.md#padding)). Padding the payload without key 5 to the multiple was not taken, because the key's own 1 to 3 bytes would show the true size again; nor was padding outside the CBOR, at the encryption layer, which needs its own length field and goes against RFC 0002's padding inside the payload.

`ncdb-core` implements them in `src/seal.rs`. `crates/ncdb-core/tests/vectors/generate.py` writes a test vector for a signed, sealed change from this description with independent libraries.

### Member certificate

```text
member certificate (CBOR map, canonical)
├── 1 account key        32 bytes, the account's Ed25519 public key
├── 2 member id          32 bytes, the certified member
├── 3 kind               uint: 1 device, 2 agent, 3 sub-agent
├── 4 parent member id   32 bytes; sub-agents only
├── 5 signature          64 bytes
└── 6 statement          map, the account key statement that names key 1 (see below);
                         absent before accounts exist
```

- **Device and agent** (kind 1 and 2): the account key signs `H("nocentraldb/member-cert" || canonical map of keys 1 to 4)`.
- **Sub-agent** (kind 3): the parent member's signing key signs `H("nocentraldb/sub-agent-cert" || canonical map of keys 1 to 4)`. Key 1 carries the parent's account key, so the sub-agent is attributed to that account. A member checks it against the parent's own certificate, which must be of kind 2 or 3 and name the same account key. A separate context string keeps a parent's certificate signature from ever passing as an account's. Every kind of member certificate signed by the account key was not taken: that cannot work for a sub-agent, because the parent agent does not hold the account key, and must not (see [Sub-agents get an ad-hoc space](#sub-agents-get-an-ad-hoc-space)).

The member id covers both public keys, so the certificate binds them too.

The certificate carries the [account key statement](#account-key-statement) as key 6, so a member checks a chain of two: the statement against the account's recovery key, then the certificate against the account key the statement names ([RFC 0010, "The account's identity"](0010-accounts.md#the-accounts-identity)). Key 5 does not cover key 6; the statement carries its own signature. Key 6 holds the statement as a nested CBOR map, not a byte string with the encoded map. Key 6 is absent on a certificate written before accounts exist, while each database draws its own account key ([The account key](#the-account-key)). A sub-agent's certificate carries the statement of its parent's account.

### Account key statement

```text
account key statement (CBOR map, canonical)
├── 1 recovery key     32 bytes, the account's identity, an Ed25519 public key
├── 2 account key      32 bytes, the current account key
├── 3 number           uint: 1 for the first account key, higher with each new one
└── 4 signature        64 bytes: the recovery key signs
                       H("nocentraldb/account-key-statement" || canonical map of keys 1 to 3)
```

It is the only thing the recovery key signs. A statement with a higher number replaces the one before; [RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device) says what that does and where it stops.

### Recovery key

```text
recovery key seed = HKDF-SHA256(ikm = the recovery code's 128 bits (16 bytes), salt = none,
                                info = "nocentraldb/recovery-key")                         32 bytes
```

The seed is the recovery key's Ed25519 secret. The recovery code encodes the 128 bits as twelve words from the BIP-39 English word list; BIP-39's step that stretches the words with PBKDF2 into a wallet seed is not used ([RFC 0010, "The recovery code"](0010-accounts.md#the-recovery-code)).

### Space-key backup

The space-key backup keeps a space readable with the recovery code alone ([RFC 0010, "Backing up a space's keys"](0010-accounts.md#backing-up-a-spaces-keys)). The recovery code derives the backup key, and each backed-up space key is sealed to it:

```text
backup secret = Argon2id(password = the recovery code's 128 bits (16 bytes),
                         salt     = first 16 bytes of SHA-256("nocentraldb/space-backup-salt" || identity (32 bytes)),
                         t = 3, m = 64 MiB, p = 4, output 32 bytes)                   (RFC 9106)
backup seed   = HKDF-SHA256(ikm = backup secret, salt = none,
                            info = "nocentraldb/space-backup-key")                      32 bytes
backup key    = the X-Wing key pair whose private key is the backup seed;
                its public key is 1,216 bytes

space-key backup (CBOR map, canonical)
├── 1 space id      16 bytes
├── 2 identity      32 bytes, the recovery key of the account it is for
├── 3 keys          array, one per head: {1 generation id (8 bytes), 2 sealed key (1,168 bytes)}
├── 4 writer        32 bytes, the member id of the device that wrote it
└── 5 signature     64 bytes: the writer's member signing key signs
                    H("nocentraldb/space-backup" || canonical map of keys 1 to 4)

sealed key: the 32-byte space key of that generation, sealed with HPKE in base mode,
            suite X-Wing / HKDF-SHA256 / ChaCha20-Poly1305, to the backup key, with
            info = "nocentraldb/space-backup" || space id (16 bytes) ||
                   generation id (8 bytes, big-endian) || identity (32 bytes)
            bytes: the X-Wing encapsulated key (1,120 bytes) first, then the
                   ciphertext of the space key and its tag (48 bytes)
```

**The salt** derives from the identity, so every device and every recovery computes it and nothing is stored. A random salt kept at the relay was not taken: more state, and two devices that opt in at once could draw two.

**The backup seed** is the X-Wing private key, and the public key follows from it, so only the code holds the secret half. The public key reaches the account's other devices through the account space ([RFC 0010, "Opting a space in"](0010-accounts.md#opting-a-space-in)).

**The signature** follows this section's rule: a context string of its own and a canonical map, as the account key statement does. An unsigned backup was not taken: the relay could not check who wrote it.

**The `info`** binds each sealed key to its space, its generation and the account, as the [key envelope](#key-envelope)'s `info` binds space, generation and recipient. The generation id is RFC 0008's 64-bit id. One backup holds every head's key; one backup per head was not taken: more items, nothing gained.

**The bytes of a sealed key** come in the order in which HPKE's single-shot seal returns them, the order RFC 0019 uses for its sealed pairing request: one convention across the project. A sealed key is 1,168 bytes: the 1,120-byte encapsulation, the 32-byte space key and the 16-byte tag.

### Pairing answer

When a device joins an account, the answer carries the account key sealed with HPKE to the new device's X25519 key: the construction of the [key envelope](#key-envelope), under its own `info` label, `"nocentraldb/account-key"`. The `info` input is that label alone: no space id, generation or recipient member id follows it, because an account key belongs to no space and is sealed to one device's key. The HPKE plaintext is the 32-byte Ed25519 secret seed of the account key. A label of its own keeps an account key from ever being opened as a space key ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)).

When the answer goes through the pairing mailbox, the whole answer is sealed once more to the new device, around this seal ([Pairing request and answer](#pairing-request-and-answer)).

### Pairing mailbox key

Every device of an account derives the same X25519 key pair from the account key, the account's **mailbox key**, to which a new device seals its pairing request ([RFC 0019, "The mailbox key"](0019-pairing-through-the-relay.md#the-mailbox-key)):

```text
mailbox seed   = HKDF-SHA256(ikm = the account key's 32-byte Ed25519 seed, salt = none,
                             info = "nocentraldb/pairing-mailbox-key")                    32 bytes
mailbox key    = DeriveKeyPair(mailbox seed) of the HPKE KEM DHKEM(X25519, HKDF-SHA256)
                 (RFC 9180, section 7.1.3)
```

The key is derived, not converted: using one secret as an Ed25519 key and an X25519 key was not taken ([The member key](#the-member-key)), and an HKDF output under a context of its own is an independent key, as the [recovery key](#recovery-key) is derived from the recovery code. A new account key gives a new mailbox key.

### Mailbox record

The account key signs the mailbox key, so that a new device that knows only the account's identity can check it:

```text
mailbox record (CBOR map, canonical)
├── 1 statement     map, the account key statement that names the account key and its number
├── 2 mailbox key   32 bytes, the mailbox key's X25519 public key
└── 3 signature     64 bytes: the account key that key 1 names signs
                    H("nocentraldb/pairing-mailbox" || canonical map of keys 1 and 2)
```

An Ed25519 signature is deterministic, so every device of the account writes the same bytes for the same account key. A new device checks the statement against the identity, then the signature against the account key the statement names, and refuses the record otherwise.

### Pairing request and answer

A **pairing request** is the new device's [invitation](#invitation), version 2 or, for a database that links its own account, version 1, sealed to the mailbox key. A **pairing answer through the mailbox** is RFC 0010's pairing answer, sealed to the new device's agreement key, which its invitation carries. Both use HPKE in base mode with the suite of the [key envelope](#key-envelope), and pad their plaintext so that every request and every answer has one size. The request:

```text
plaintext  = invitation length (2 bytes, big-endian) || invitation bytes || zero bytes up to 269 bytes
info       = "nocentraldb/pairing-request" || recovery key (32 bytes) || statement number (8 bytes, big-endian)
aad        = empty
sealed     = HPKE encapsulated key (32 bytes) || ciphertext and tag (285 bytes)                   317 bytes
```

The answer:

```text
plaintext  = answer length (2 bytes, big-endian) || answer bytes || zero bytes up to 350 bytes
info       = "nocentraldb/pairing-answer" || recovery key (32 bytes) || new device's member id (32 bytes)
aad        = empty
sealed     = HPKE encapsulated key (32 bytes) || ciphertext and tag (366 bytes)                   398 bytes
```

The request's `info` binds it to the account and to the mailbox key it was sealed to; the answer's binds it to the account and to the new device's member id. A reader refuses a request or an answer whose length field points past its padded plaintext, or whose padding holds a byte that is not zero, as one that does not open. For a device, the account key inside the answer stays sealed under the label `"nocentraldb/account-key"` ([Pairing answer](#pairing-answer)). [RFC 0019, "The request and the answer"](0019-pairing-through-the-relay.md#the-request-and-the-answer) says what the account's devices and the new device check once they open them. Test vectors of RFC 0019 pin the mailbox key, the record and both seals.

### Account fingerprint

```text
account fingerprint = SHA-256("nocentraldb/account-fingerprint" || recovery key (32 bytes))
```

People compare it as 60 digits in twelve blocks of five: the 32-byte hash read as one big-endian number, taken modulo 10^60 ([RFC 0010, "The fingerprint"](0010-accounts.md#the-fingerprint)). It is the recovery key's, so it stays the same when the account key changes. For an account whose certificates carry no statement yet, such as one a database drew before RFC 0010 was built, both SDKs compute it the same way over the account key in place of the recovery key.

Every fingerprint, the account's and a member's, also shows as **32 words**, one per byte of the 32-byte hash, in the order of its bytes, from the PGP word list: a byte at an even offset takes its word from the list's two-syllable words, a byte at an odd offset from its three-syllable words. They are shown in eight blocks of four, with the list's own capitals ([RFC 0019, "The fingerprint as words"](0019-pairing-through-the-relay.md#r2-the-fingerprint-as-words)). The words carry all 256 bits, where the 60 digits carry about 199; they are a second way to show the same hash, not a shorter one. The list is committed with its SHA-256 under `docs/rfc/vectors/0019/`, and both SDKs read the same 512 words.

### Invitation

A member's invitation carries its public identity to an admin of a space, over any channel the app has: a link, a QR code, a message ([Sharing a space key with a new member](#sharing-a-space-key-with-a-new-member), step 1). It travels as text: the prefix `ncdb-invite-1:` followed by base64url ([RFC 4648, section 5](https://www.rfc-editor.org/rfc/rfc4648#section-5)) of the bytes below, without padding (2026-11-10, NOC-141). It holds only public data.

| Offset | Length | Field | Bytes |
| --- | --- | --- | --- |
| 0 | 1 | version | `1` |
| 1 | 32 | signing key | the member's Ed25519 public key |
| 33 | 32 | agreement key | the member's X25519 public key |
| 65 | 32 | account key | key 1 of the [member certificate](#member-certificate) |
| 97 | 1 | kind | key 3 of the certificate: `1` device or `2` agent |
| 98 | 64 | certificate signature | key 5 of the certificate |
| 162 | 1 | statement | `0`: the certificate carries no [account key statement](#account-key-statement); `1`: the three fields below follow |
| 163 | 32 | recovery key | key 1 of the statement |
| 195 | 8 | number | key 3 of the statement, big-endian, at least 1 |
| 203 | 64 | statement signature | key 4 of the statement |

An invitation of version 1 is 163 bytes without a statement and 267 bytes with one, about 230 and 370 characters as text. A reader rebuilds the rest: the member id from the two public keys ([The member key](#the-member-key)), which is key 2 of the certificate; the certificate's key 4 is absent, since only a device or an agent invites itself, and a sub-agent is added by its parent ([Sub-agents get an ad-hoc space](#sub-agents-get-an-ad-hoc-space)); the statement's key 2 is the certificate's key 1, the account key it names; and the [account fingerprint](#account-fingerprint) comes from the recovery key, or from the account key while there is no statement. Stored once each, no field can contradict another.

A reader refuses the text with `invalidValue`, and reads nothing from it, when the prefix is not `ncdb-invite-1:`, when the rest is not unpadded base64url, when the version byte is not one it knows, when the kind is not `1` or `2`, when the statement byte is not `0` or `1`, when the number is 0, or when the length is not the one the statement byte gives. Reading an invitation checks its shape only. Whether the certificate holds is checked when an admin adds the member, which refuses one that does not with `invalidCertificate` ([RFC 0009, "Invitations and members"](0009-sdk-api.md#invitations-and-members)). The version byte lets a later layout come with the same prefix; a reader that does not know it says so, instead of reading wrong fields.

**Version 2: a member waiting to be paired.** A database opened for pairing has no certificate yet ([RFC 0010, "Adding a device or an agent to an account"](0010-accounts.md#adding-a-device-or-an-agent-to-an-account)), so its invitation is version 2, under the same prefix (2026-11-12, NOC-285):

| Offset | Length | Field | Bytes |
| --- | --- | --- | --- |
| 0 | 1 | version | `2` |
| 1 | 32 | signing key | the member's Ed25519 public key |
| 33 | 32 | agreement key | the member's X25519 public key |
| 65 | 1 | kind | `1` device or `2` agent, the kind it asks to be paired as |

It is 66 bytes, about 90 characters as text, and a reader refuses it with `invalidValue` when its kind is not `1` or `2` or its length is not 66. Only pairing accepts it: an admin's `members.add` refuses it with `invalidCertificate`, because a member without a certificate cannot join a space. Version 1 stays as it is. Changing version 1, with a byte after the kind that says whether a certificate follows, was not taken: readers already written would refuse the new form.

**Version 3: a sub-agent before its parent adds it.** A sub-agent's database holds no account and no certificate; its parent agent signs its certificate when it adds it to a space ([Sub-agents get an ad-hoc space](#sub-agents-get-an-ad-hoc-space); [Member certificate](#member-certificate)). Its invitation is version 3, under the same prefix (2026-11-15, NOC-320 Q1):

| Offset | Length | Field | Bytes |
| --- | --- | --- | --- |
| 0 | 1 | version | `3` |
| 1 | 32 | signing key | the member's Ed25519 public key |
| 33 | 32 | agreement key | the member's X25519 public key |

It is 65 bytes, about 90 characters as text, and a reader refuses it with `invalidValue` when its length is not 65. It carries no kind: version 3 is always a sub-agent. Its fingerprint is the member's own, as version 2's is, since its account is its parent's and the parent compares nothing. Only an agent's `members.add` takes it, refusing it on a device's or a sub-agent's database with `notAllowed`; pairing refuses it, because a sub-agent is never paired into an account. Version 2 with kind `3` was not taken: version 2 means a member asking to be paired, which pairing would then have to refuse by its kind rather than by its version.

`docs/rfc/vectors/0003/` holds four invitations, version 1 without and with a statement, version 2 and version 3, as text and as bytes, with every field in `fields.txt`; both SDKs check them. A fixed layout was taken because it is compact enough for a QR code and has one way to write each invitation. JSON with hex fields was not taken: about twice as long, so a QR code gets dense, and with more than one way to write the same invitation. CBOR was not taken either: the certificate's own canonical map would carry its keys a second time, and a person or a parser could not tell an invitation from other CBOR without a prefix anyway.

### Account sign-off of a shred

```text
sign-off (CBOR map, canonical)
├── 1 account key        32 bytes
└── 2 signature          64 bytes, over
                         H("nocentraldb/shred-sign-off" || space id (16 bytes) ||
                           person-key id (16 bytes) || performer member id (32 bytes))
```

The sign-off is valid when its account holds an admin member in the space, and is not the account of the performer's certificate, as RFC 0008 requires. When the performer's account is the only one with an admin member, RFC 0008 lets another account with a writer member sign off; a reader's never does ([RFC 0008, "Roles and rights"](0008-membership.md#roles-and-rights)). It names no work order, so the relay does not learn which sealed change was one. Replaying it gains nothing: it can only authorise the same performer to shred the same person key in the same space, which happens once.

### Account signature

An app proves that it acts for an account by having the account key sign bytes it chooses, under a context it names, such as `"nexflow.it/agent-login"`; anyone who knows the account's identity verifies it without a database ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices)). The account key signs:

```text
H("nocentraldb/account-signature" || recovery key (32 bytes) ||
  context length (1 byte) || context || bytes length (8 bytes, big-endian) || bytes)
```

- **The context** is 1 to 64 bytes, each a printable ASCII character other than the space (0x21 to 0x7E). Its length in front of it keeps one context and its bytes apart from another context with other bytes: `"a/b"` and `"a"` with bytes that start with `/b` give different inputs.
- **The bytes** are at most 65,536. An app that signs more signs a hash of it.
- **The recovery key** is the account's identity, which the verifier names. It binds the signature to that identity: an account key that another recovery key's statement claims, without holding it, cannot pass the account's signatures as its own.

The account key signs nothing else whose hash input starts with this context string, and every other input it signs starts with a context string of its own that is no prefix of this one, so a signature made here is never valid as a member certificate, a link statement, a shred's sign-off or any other record of this RFC, and a signature under one context is never valid under another.

```text
account signature (CBOR map, canonical)
├── 1 statement          map, the account key statement (keys 1 to 4) that names the signing key
└── 2 signature          64 bytes, the account key's Ed25519 signature over the hash above
```

It verifies when it is canonical CBOR with exactly these two keys; its statement's key 1 is the identity the verifier names, its statement's number is at most 2^53 − 1, and the recovery key's signature over the statement holds; the context and the bytes are within the limits above; and the account key the statement names signs the hash above. Both signatures are checked strictly: a small-order public key or point R fails, as do a non-canonical S and a non-canonical encoding. A verifier that accepts the signature answers the statement's number (key 3), the number of the account key that signed; the limit on it keeps that number exact as a TypeScript `number`, and an account replaces its account key once for each lost device, far below it.

**What it does not prove.** The verifier keeps no state, so it accepts any account key a statement of the identity ever named, an older one included. After a lost device was answered with a new account key ([RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device)), whoever holds the lost device can still make signatures that verify, under any context: the new account key stops it in spaces, not here. The number the verifier answers lets an app stop it too: an app that keeps the highest number it has seen for an identity, and refuses a signature with a lower one, refuses the earlier account key once it has seen a signature by the new one. The signature carries no time: an app that must refuse a replay puts a fresh challenge or a time into the bytes it signs.

Test vectors pin it ([vectors/account-signature](vectors/account-signature/)).

### Person-key record

The writer of a person-key record signs, with Ed25519 and its member key:

```text
SHA-256("nocentraldb/person-key-record" || space id (16 bytes) || person-key id (16 bytes) || generation (8 bytes, big-endian) || writer member id (32 bytes) || wrapped bytes)
```

The context comes first, the fields of fixed length follow, and the one field of variable length, the wrapped bytes, comes last, as in the [account sign-off of a shred](#account-sign-off-of-a-shred). The space id keeps a record from being replayed into another space. The relay checks the signature before it stores a record, and every member checks it before it accepts one. Two other inputs were not taken. The canonical CBOR of the record without its signature, with the space id as key 0, would be a second way of building signature inputs. The record hash in place of the wrapped bytes would make every field fixed in length, but the wrapped bytes would be hashed twice and the signature would depend on a second hash.

The wrapped bytes are the person key, encrypted under a subkey of the space key of the record's generation:

```text
person-key subkey = HKDF-SHA256(ikm = the space key of the record's generation, salt = none,
                                info = "nocentraldb/person-key-wrap" || space id (16 bytes) ||
                                       generation id (8 bytes, big-endian))
associated data   = space id (16 bytes) || generation id (8 bytes, big-endian) ||
                    person-key id (16 bytes)                                         40 bytes
wrapped bytes     = nonce (24 bytes) || ciphertext (32 bytes) || tag (16 bytes)       72 bytes
  plaintext       = the 32-byte person key
  AEAD            = XChaCha20-Poly1305, random nonce
```

It follows the [key-chain subkey](#key-chain-subkey): a subkey of the generation's key with a label of its own, the space and the generation in its `info`, and the associated data in the same shape, so a wrap cannot be moved to another person, another generation or another space. The writer is bound by the record's signature, not by the wrap. The layout is the one for everything a space key seals. The label is not a prefix of another label, and no other label is a prefix of it; the plain `"nocentraldb/person-key"` was not taken, because it is a prefix of the commitment's and the record's context strings. The person-key id alone as associated data was not taken: the subkey already binds the space and the generation, but the key chain's shape keeps one way of building associated data. Nor was the generation's content key, which would share a key with the sealed payloads, while every use of a space key has a subkey of its own. The owner decided the wrapped bytes on NOC-209 (2026-11-11). `crates/ncdb-core/tests/vectors/membership/generate.py` writes a test vector for them with independent libraries.

### Personal value

A personal field's value is sealed under a subkey of the person key (2026-11-12, NOC-244):

```text
personal-value subkey = HKDF-SHA256(ikm = the person key, salt = none,
                                    info = "nocentraldb/personal-value")
associated data       = "nocentraldb/personal-value" || space id (16 bytes) ||
                        object id (16 bytes) || person-key id (16 bytes) ||
                        collection name || field name
                        each name: its length in bytes (2 bytes, big-endian) || its UTF-8 bytes
sealed value          = nonce (24 bytes) || ciphertext || tag (16 bytes)
  plaintext           = the canonical CBOR of the value, as argument 1 of a set would carry it
  AEAD                = XChaCha20-Poly1305, random nonce
```

The operation carries `{1: person-key id, 2: sealed value}` as argument 1 of a set ([RFC 0004, "The arguments of each operation"](0004-merge-rules-basic-types.md#the-arguments-of-each-operation)).

- **A subkey, not the person key itself.** Every other use in this RFC derives a subkey of its own, so one key never serves two purposes. Encrypting with the person key directly was not taken: nothing else uses it today, but nothing would stop a later use from colliding with it. The label is not a prefix of another label, and no other label is a prefix of it.
- **The associated data** starts with the context and the fields of fixed length, as every signed or sealed input of this RFC does. The field is named by its collection and its name, as [RFC 0002](0002-change-and-log-format.md#operations-object-field-and-value) names it, and each name carries its length, so two names can never run together. A canonical CBOR map of the same values was not taken: no other associated data in this RFC is CBOR.
- **The layout** is the one for everything a space key seals. The nonce as a key of its own, beside the ciphertext, was not taken: one more key, for no gain.
- **The plaintext** is the value as is, so opening it gives exactly what the field would hold unsealed. A type tag followed by raw bytes was not taken: a second encoding to specify and test.

`docs/rfc/vectors/0003/personal_value.py` writes a test vector of each part, and of the operations that carry it, with independent libraries; `scripts/rfc-personal-fields.test.mjs` checks them again with Node's own primitives.

### Sealed file

A stored file is padded, then sealed under its file key in chunks of 64 KiB, each on its own ([RFC 0022, "Format of a sealed file"](0022-files-and-images.md#format-of-a-sealed-file)):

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

- **Padding.** Before sealing, the writer pads the file with zero bytes to the length the Padmé rule gives ([RFC 0022, "Padding"](0022-files-and-images.md#padding)). The reference carries the true size, so a reader cuts the padding off.
- **Chunks.** Every chunk but the last holds 64 KiB of the padded file; the last holds the rest, 1 to 65,536 bytes, and an empty file is one empty last chunk. A sealed file whose chunks do not follow this is damaged. The associated data names each chunk's index and whether it is the last, so chunks can neither be reordered nor cut off: the STREAM construction, which age also follows. Each chunk takes a random nonce, as everything a space key seals does.
- **The subkey** follows the rule of this RFC: no key serves two purposes, and the label `"nocentraldb/file-chunk"` is not a prefix of another label, nor another label a prefix of it. The file key seals nothing else.
- **The file id** is a hash of the 8 MiB parts' hashes, so the relay can check it from the checksums its object store keeps for each part, without reading the bytes ([RFC 0007, "Stored files"](0007-relay.md#stored-files)). Its input starts with the context string `"nocentraldb/file-id"`, the first part's with the header.
- **The suite** in the header is RFC 0002's suite id, so a later suite can change the primitives without a new format version.

A member opens a chunk only after its tag verifies, and reports a stored file whose id, chunks or tags fail as `damaged`, naming the member who wrote the file into the space: of the references to it, live ones first, the one that arrived first on this device, also when no field refers to it any more (pm, 2026-12-21, NOC-853).

### Key-chain subkey

The key chain entry encrypts each previous generation's key under a subkey of the new generation's key:

```text
key-chain subkey = HKDF-SHA256(ikm = new generation's key, salt = none,
                               info = "nocentraldb/key-chain" || space id (16 bytes) ||
                                      new generation id (8 bytes, big-endian))
```

Each previous key is encrypted with XChaCha20-Poly1305 under that subkey, with a random nonce. The associated data is the space id, the new generation id and that previous generation id, so an encrypted key cannot be moved to another place in the list or to another entry:

```text
associated data = space id (16 bytes) || new generation id (8 bytes, big-endian) ||
                  previous generation id (8 bytes, big-endian)                          32 bytes
```

It has no label, because the subkey's `info` already carries one, and it encodes the generation ids as the subkey's `info` does. A label in front, such as `"nocentraldb/previous-key"`, as the key envelope's `info` has one, was not taken: a few more bytes, to separate a use the subkey already separates.

```text
encrypted previous key = nonce (24 bytes) || ciphertext (32 bytes) || tag (16 bytes)     72 bytes
  plaintext            = the previous generation's 32-byte space key
  AEAD                 = XChaCha20-Poly1305, random nonce
```

It is the layout of a [sealed payload](#sealed-payload) and of the [model id field](#model-id-subkey): one layout for everything a space key seals. Every key chain entry stores its previous keys this way, a merge rotation's included, which lists every head as previous ([RFC 0008, "Key chain entry"](0008-membership.md#key-chain-entry)). A CBOR map `{1: nonce, 2: ciphertext and tag}`, about 76 bytes, was not taken: a second layout to read, for room it does not need. Nor was a deterministic nonce, 48 bytes, which could repeat a nonce under one key when two rotations name the same generation.

### Model-id subkey

The genesis of a space carries the creator's `model.id` ([RFC 0005, "Data from a newer model"](0005-schema-and-model-lock.md#data-from-a-newer-model)) sealed, so that members can read it and the relay cannot ([RFC 0008, "Genesis"](0008-membership.md#genesis)). It is sealed under a subkey of generation 1's key:

```text
model-id subkey = HKDF-SHA256(ikm = generation 1's space key, salt = none,
                              info = "nocentraldb/model-id" || space id (16 bytes))
model id field  = nonce (24 bytes) || ciphertext (16 bytes) || tag (16 bytes)     56 bytes
  plaintext       = model.id as its 16 raw bytes
  AEAD            = XChaCha20-Poly1305, random nonce
  associated data = "nocentraldb/model-id" || space id (16 bytes) || creator member id (32 bytes)
```

Every member can open it, because every member holds generation 1's key through the key chain; the relay holds no space key. The associated data binds the field to its space and its creator, so it cannot be copied into another genesis. RFC 0008 places the field in the genesis, as its key 13.

**Why the label cannot collide.** The content key of generation 1 derives from the same key. Its `info` starts with `"nocentraldb/content-key"`, the key-chain subkey's with `"nocentraldb/key-chain"`, and the model-id subkey's with `"nocentraldb/model-id"`. No label is a prefix of another, and each is followed by fields of fixed length, so two different labels never give the same `info` bytes, and HKDF gives unrelated subkeys for different `info`. The label is new, used for nothing else, and the subkey seals only this one field per space.

### Key envelope

The HPKE `info` input is `"nocentraldb/key-envelope" || space id (16 bytes) || generation id (8 bytes, big-endian) || recipient member id (32 bytes)`. The generation id is RFC 0008's 64-bit id: a 16-bit ordinal and a 48-bit tag that the members derive. The HPKE ciphertext is the 32-byte space key of that generation.

A note on the 48-bit tag: a member cannot choose a collision with a single try, but an admin that wants to can search about 2⁴⁸ member keys for one whose tag collides with a rotation it expects. RFC 0008 then rejects both entries. That attack only blocks a rotation, which a malicious admin can do more simply by not rotating; it exposes no key. Still, it is cheap enough to name.

### Not defined here

- **Revoking a member certificate.** There is no account-wide log in which a revocation would live and that every space's members read. A lost or compromised member is removed from every space it belongs to (RFC 0008), which is what keeps it from reading anything new. RFC 0010 keeps it that way and adds a new account key under the same recovery key, which stops new certificates in the account's name ([RFC 0010, "Losing a device"](0010-accounts.md#losing-a-device)).
- **Deleting a space** at the relay and on every member, such as an ad-hoc space that synced. It is a question of the relay's storage and of each member's copy, not of keys: the keys go with the space. It belongs to RFC 0008 or a later RFC. A local ad-hoc space is deleted locally and needs no format.

## How the SDK hides keys

A developer works with spaces, members and work orders. The SDK does everything with keys (principle 5):

```ts
import { nc } from "@nocentraldb/sdk";

const db = await nc.open({ model, lock });           // creates this member's key on first open
const project = await db.spaces.create();            // creates the space key

await project.members.add(invitation, { role: "writer" });       // checks the certificate, writes the envelope
const removal = await project.members.remove(memberId);          // rotates the space key
removal.notice; // "The removed member keeps its copy of everything it received before now."

await db.workOrders.erase({ person: customerId });   // shreds the person key after a second account signs off
```

The names are [RFC 0009](0009-sdk-api.md)'s, except `db.workOrders.erase`, which stays a sketch until the work-order RFC. In 0.1 an erasure runs through `Db::erase` of the Rust SDK, an interim call that the work-order RFC will replace (2026-11-20, NOC-362). A space has no name in the SDK: the app keeps a name in its own model ([RFC 0009, "Spaces"](0009-sdk-api.md#spaces)). What the SDK does underneath:

- **Creates** the member key on first open, the space key with the space, a person key on the first personal field for a person in a space, and the next generation on every removal.
- **Stores** private keys in the platform's keystore, or in the key file a headless agent names, and never hands their bytes to the app: the Keychain on macOS and iOS, the Android Keystore, the Windows credential store, the Secret Service on Linux, and in the browser a non-extractable WebCrypto key that wraps the core's keys in IndexedDB ([The member key](#the-member-key) gives its layout). Only the file's permissions protect a key file.
- **Offers no API that returns key bytes.** The developer handles member ids, invitations and fingerprints, which are public. A private key leaves a device only when a person pairs a new device of the account: the account key travels to it sealed to the new device's member key ([Pairing answer](#pairing-answer)). Recovery derives the recovery key on the device where the person enters the code, so nothing leaves a device for it.
- **Says what a permission change means.** Removing a member, moving data between spaces, creating an ad-hoc space and running an erasure return a notice that states the limits above in plain words, so the developer can pass them on. Moving data between spaces returns the notice `objectMoved`, which [RFC 0016](0016-moving-an-object.md#the-sdk-call-and-its-notice) defines with the move. The notice of invitations comes later, with the call that returns it (2026-11-20, NOC-362). A change of how permissions behave is never silent (GENESIS.md, "What it must never do").

`members.add` takes an invitation and `members.remove` a member id, and every call that changes who can read what (`members.add`, `members.remove`, `workOrders.erase`, invitations) returns a notice. A developer then never handles key material, and a change of who can read what is never silent. Public keys passed to `members.add` were not taken: a public key is not secret, but passing an invitation or a member id keeps developers away from key material altogether. [Use case 3](../use-cases.md#3-an-outside-agent-limited-to-one-space) shows `members.add(invitation)` and `members.remove(memberId)`.

## Keys never reach logs, errors or telemetry

No key, no content and no personal field is ever written to a log, an error message, telemetry or a crash report (GENESIS.md, "Never write content, keys or personal fields into logs"). The rules for the implementation:

- **Secret types do not print.** Every type that holds key bytes or plaintext implements `Debug` as `[redacted]` and has no `Display`. Key bytes are wiped from memory when dropped (`zeroize`).
- **Errors carry ids and kinds, not bytes.** "Decryption failed for change C in space S, generation 4" is fine; the ciphertext, the plaintext and the key are not part of any error.
- **No payload at any log level**, including trace and debug builds.
- **The core sends no telemetry.** If an app adds its own, it sees only what the SDK's public types expose, and none of those holds a secret.
- **The relay logs only what it already sees:** ids, sizes and times. That is the metadata named above, and the relay must not keep more of it than it needs to operate.
- **A test proves it.** The implementation ticket adds a test that fills keys, content and personal fields with recognisable canary values, drives every error path and formats every public type, and fails if a canary appears in any output.

## Group key distribution: options compared

We compared existing protocols for distributing a group key rather than designing a new one. The three candidates:

| | Per-member wrapped space key | Sender keys | MLS (RFC 9420) |
| --- | --- | --- | --- |
| Used by | Keybase teams, 1Password vaults, many end-to-end encrypted file stores | Signal and WhatsApp groups | Webex, Wire, XMTP; via OpenMLS in Rust |
| Cost to add a member | 1 envelope | 1 envelope per sender to the new member, n in total | O(log n) path update |
| Cost to remove a member | n-1 envelopes | Every remaining sender re-sends its key: O(n²) messages | O(log n) path update |
| Forward secrecy | No, within a generation | Yes, per message | Yes, per epoch |
| Recovery after a member's key leaks | At the next rotation | At the next re-keying | At the next commit |
| A new member reads history | Yes, through the key chain | No, by design | No, by design |
| Concurrent changes to membership | Both rotations stay valid; deterministic pick | Works, but messy | Needs one total order of commits per group; two islands fork the group |
| What the relay must do | Store envelopes and serve each member its own | Relay pairwise messages | Act as the delivery service and order every commit; it still holds no key |
| Rust crate | Built from the primitives above | Built from the primitives above | `openmls` (audited by SRLabs; one high-severity finding, fixed) |

**NoCentralDB uses the per-member wrapped space key**, with generations and a key chain. It is the only one of the three that gives a new member the full history, which NoCentralDB promises (every member keeps the complete log). It needs no ordering of membership changes, so island mode keeps working. And it costs the relay only storage of opaque envelopes. Its price is no forward secrecy within a generation and a removal cost that grows with the number of members, which is acceptable because spaces are meant to be small and removals rare.

Not taken:

- **MLS**: its forward secrecy deletes the keys a new member would need to read history, and its commits need one total order, which a relay could impose but island mode cannot. We would be fighting the protocol's design goals. A future space type that does not need history, such as a chat, could use MLS; that is not for v1.
- **Sender keys**: no history for new members either, and the cost of a removal grows with the square of the space's size.
- **A key server that holds space keys**, such as a cloud KMS shared by all members: the relay's operators or the cloud provider could read content. Principle 1 forbids it.
- **One key per object**: finer erasure, but the number of envelopes explodes, and person keys already give erasure where it is needed.

## Agreement with GENESIS.md and RFC 0001

This RFC follows GENESIS.md and RFC 0001: the relay holds no keys and checks only signatures and membership; every reader, a cloud agent included, is a member with its own key; a sub-agent gets an ad-hoc space; work orders that cannot be undone need a second account; shredding leaves signatures intact; the SDK manages keys; and primitives are combined, not invented. [Primitives](#primitives) gives each crate's audit, or that it has none we know of; for the space-key backup, the owner accepted `argon2`, `x-wing` and `ml-kem` without one.

It makes them more precise in these points:

- **"One key per person"** (GENESIS.md, "Shred and audit") is one key per person per space ([The person key](#the-person-key)). An erasure still destroys every key of that person, but it is more than one key.
- **The limits of erasure.** GENESIS.md and RFC 0001 name offline devices, exports, unmarked free text and an agent running as the user. This RFC adds two that RFC 0001 also lists: a modified client that ignores the shred, and a member that obtains a relay backup taken before the shred. Both follow from the fact that a key once held cannot be taken back.
- **A removed agent receives no new changes** from the relay. A member that has not yet seen the removal may still write under the old generation, which the removed agent could read if it got hold of those changes ([Removing a member and rotating the space key](#removing-a-member-and-rotating-the-space-key)). Use case 3 says so.
- **Use case 3 passes an invitation** to `members.add`, not a public key, so a developer never handles key material ([How the SDK hides keys](#how-the-sdk-hides-keys)).
- **Without the key, a copy is unreadable** only on a device that deleted the key; a device that never comes back keeps it. Use case 1 names that limit where it makes the claim.
- **Post-quantum.** v1 does not resist an attacker who records ciphertext today and has a quantum computer later ([Not post-quantum in v1](#not-post-quantum-in-v1)). Principle 4 asks us to say so, and RFC 0001 does.

## Sources

- RFC 8032 (EdDSA), RFC 9180 (HPKE), RFC 8439 (ChaCha20-Poly1305), RFC 5869 (HKDF), FIPS 180-4 (SHA-256), RFC 9420 (MLS); the IRTF draft for XChaCha20; BIP-39 for the word list of the recovery code.
- Quarkslab, security audit of the dalek libraries, 2019.
- NCC Group, RustCrypto AES-GCM and ChaCha20+Poly1305 implementation review, 2020.
- The `hpke` crate's README, on its audit status.
- SRLabs, audit of OpenMLS, sponsored by the Sovereign Tech Agency.
- RustSec advisories RUSTSEC-2022-0093 and RUSTSEC-2024-0344.

## How this RFC relates to the others

[RFC 0001](0001-nocentraldb.md) describes the whole design; this RFC fills in the part about keys. [RFC 0010](0010-accounts.md) builds accounts on the account key defined here. The byte layout of a change and of the log belongs to [RFC 0002](0002-change-and-log-format.md), and this RFC uses its terms without defining the bytes.

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0003` lists each decision whose topics name `rfc-0003`, with its date and its file.
