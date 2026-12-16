# Getting started with the Rust SDK

This guide builds a small task list on NoCentralDB's Rust SDK, the crate `nocentraldb`. You start with one database on one device. Then you share a space with a second device through a relay that cannot read it, pair a second device of your own account, and keep the account's recovery code.

NoCentralDB 0.5 is a pre-release: this guide uses only what 0.5 ships, and names and formats can still change before 1.0. Every Rust snippet below is compiled by the repository's tests, so the guide cannot drift from the SDK.

For a finished app that does all of this from the command line, see [apps/tasks-rust](../apps/tasks-rust/README.md). [RFC 0009](rfc/0009-sdk-api.md) describes every call. For the TypeScript SDK in a web page, see [the browser guide](getting-started-browser.md).

## What you need

- A recent stable Rust. The repository tests with the version in `rust-toolchain.toml`.
- Node.js 24 or later and pnpm, to build the model's lock.
- A clone of this repository. In 0.5 you build your app inside it, in a folder under `apps/`, as [apps/tasks-rust](../apps/tasks-rust/README.md) does: `ncdb`, which builds the lock, comes from the clone, and so does the Rust SDK. Both are also on crates.io, as [Getting started](https://nocentraldb.io/docs/) shows.

## 1. Make the app

Make a folder `apps/my-tasks` in the clone. Its `Cargo.toml` takes the SDK from the workspace, tokio to run its async calls, and futures-util to read its streams, at the versions the repository already pins:

```toml
[package]
name = "my-tasks"
version.workspace = true
edition.workspace = true
publish = false

[dependencies]
nocentraldb.workspace = true
tokio = { version = "=1.54.1", default-features = false, features = ["rt", "macros"] }
futures-util = { version = "=0.3.34", default-features = false, features = ["std"] }
```

The folder joins the clone's Cargo workspace, which needs a target in every member, so give it a `src/main.rs` at once, even an empty `fn main() {}`; the programs below replace it.

Its `package.json` lets the schema build import the TypeScript SDK from the clone:

```json
{
  "name": "my-tasks",
  "private": true,
  "type": "module",
  "dependencies": { "@nocentraldb/sdk": "workspace:*" }
}
```

## 2. Write the model and build its lock

You write the schema once, in TypeScript, in `apps/my-tasks/model.ts`. This one has one collection, `tasks`, with a title and a status, and one index, `byStatus`, that reads the tasks of one status in title order:

```ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
    },
    {
      indexes: {
        byStatus: nc.index({ where: ["status"], orderBy: ["title"] }),
      },
    },
  ),
});
```

The SDK never reads `model.ts`. It reads `model.lock.json`, which `ncdb model build` writes from it. From the root of the clone, install the packages and build the SDK's TypeScript once, then build the lock in the app's folder:

```sh
pnpm install
node packages/sdk/build.mjs --ts-only
cd apps/my-tasks && cargo run -q -p ncdb -- model build
```

Commit `model.lock.json` with your code. Build it again after every change to the schema. The build refuses a change that devices on the old lock could not keep, such as renaming a field.

Each program below is a `src/main.rs` of the app. Run it with `cargo run` in `apps/my-tasks`, where it finds `model.lock.json`.

## 3. Open a database

A database lives in a directory the SDK owns. Its keys live in the platform's keystore: the Keychain on macOS, the Secret Service on Linux, the Credential Manager on Windows.

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data")).await?;
    println!("spaces: {}", db.spaces().list().await?.len());
    Ok(())
}
```

### Where the database lives

Your app always chooses where. `.path("data")` names a directory the SDK owns: it creates the directory and keeps the database in one SQLite file there, `nocentraldb.sqlite`. There is no default: an open with neither `.path(…)` nor `.in_memory()` is refused with `ErrorCode::InvalidValue`, so no data lands where the app did not say.

The member key, which signs everything this database writes, is not in that directory. It is in the platform's keystore, in one entry per database, named by the directory's absolute path. Moving or renaming the directory therefore loses the link to its entry: the next open fails with `ErrorCode::StorageFailed` rather than draw a new key, which could read none of its spaces. Keep the directory where you created it.

A server or an agent in a container often has no keystore. `.key_file("agent.keys")` keeps the keys in that file instead, for such a headless agent; only the file's permissions protect it, so let no other user read it. Without a keystore and without a key file, the open fails with `ErrorCode::KeyStoreUnavailable`, whose message names `key_file`. `.in_memory()` keeps the database and its keys in memory, for tests: they are gone when the `Db` is dropped.

On macOS the keychain admits a later build of your app to the entry only when it keeps the app's code-signing identifier and is signed by the same team with an Apple-issued identity. Any other build, such as each unsigned or ad-hoc build you make while developing, is kept out: macOS asks for the keychain password where it can, and otherwise, or when the person denies or cancels the prompt, the open fails with `ErrorCode::KeyStoreAccessDenied`. Its message names the keychain item and says what to do: allow the build in Keychain Access, or open the database at a new path and pair the device again. While you develop on macOS, `.key_file("dev.keys")` avoids both.

For an app, a sensible place is the platform's app-data directory, such as `~/Library/Application Support/<your app>` on macOS, `%APPDATA%\<your app>` on Windows or `$XDG_DATA_HOME/<your app>` on Linux, which a crate such as `directories` finds for you; pass it as `path`. The SDK does not pick one by itself: a server or an agent wants a directory of its own choosing.

```rust no_run
use nocentraldb::{Db, ErrorCode, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;

    // An app: the directory it chose; its keys in the platform keystore.
    let app = Db::open(OpenOptions::new(&lock).path("data")).await?;

    // A headless agent without a keystore: its keys in a file it names.
    let agent = Db::open(
        OpenOptions::new(&lock)
            .path("agent-data")
            .key_file("agent.keys")
            .agent(),
    )
    .await?;

    // A test: the database and its keys in memory, gone with the Db.
    let test = Db::open(OpenOptions::new(&lock).in_memory()).await?;

    // No place at all is refused.
    let refused = Db::open(OpenOptions::new(&lock)).await.err().ok_or("refused")?;
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    drop((app, agent, test));
    Ok(())
}
```

### Delete a database

An app deletes a database with its keys, such as one a failed import filled before it synced, or a person's database when they sign out. Drop every handle first, then delete it by its directory:

```rust no_run
use nocentraldb::{Db, DeleteDatabase, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("import")).await?;
    // … the import fails before anything synced
    drop(db);
    nocentraldb::delete_database("import").await?;

    // The headless agent's database, keys in a file; changes no relay
    // confirmed are lost here, by the app's choice.
    nocentraldb::delete_database_with(
        "agent-data",
        DeleteDatabase {
            discard_unconfirmed: true,
            key_file: Some("agent.keys".into()),
        },
    )
    .await?;
    Ok(())
}
```

It deletes the files the SDK keeps in the directory and the database's entry in the platform keystore ([RFC 0009, "Deleting a database"](rfc/0009-sdk-api.md#deleting-a-database)). A database that never reached a relay, or whose changes a relay has all confirmed, is deleted. One that holds changes no relay confirmed fails with `ErrorCode::InvalidValue`, and nothing is deleted, unless `delete_database_with` passes `discard_unconfirmed: true`; its `key_file` names a key file to delete too. A database open in this process fails with `ErrorCode::InvalidValue`. The SDK does not see a database another process has open, and that process loses what it writes after the delete. It deletes this device's copy only: the relay and the other members keep theirs. `crates/nocentraldb/src/delete_tests.rs` covers these cases.

Every call runs on the device. A read never waits for the network.

## 4. Create a space and write

Objects live in a space. A space is what you share: its members read and write it, and nobody else can. A write is one change in one space, signed and encrypted, and resolves when it is saved on the device.

```rust no_run
use nocentraldb::{Db, OpenOptions, Value};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data")).await?;

    let project = db.spaces().create().await?;
    let written = project
        .write(|tx| {
            tx.create(
                "tasks",
                [("title", Value::from("Write the README")), ("status", "open".into())],
            )?;
            tx.create(
                "tasks",
                [("title", Value::from("Buy milk")), ("status", "open".into())],
            )?;
            Ok(())
        })
        .await?;
    println!("space {}, tasks {:?}", project.id(), written.ids);

    // One create, update or delete is a write of its own.
    let task = written.ids[0];
    project.update("tasks", task, [("status", "done".into())]).await?;
    Ok(())
}
```

Both creates in the `write` are one change: other devices receive both or neither.

## 5. Read an object by its id

```rust no_run
use nocentraldb::{Db, ObjectId, OpenOptions, SpaceId};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data")).await?;
    let space: SpaceId = std::env::args().nth(1).ok_or("a space id")?.parse()?;
    let id: ObjectId = std::env::args().nth(2).ok_or("a task id")?.parse()?;

    let project = db.spaces().get(space).await?;
    if let Some(task) = project.get("tasks", id).await? {
        let title: Option<&str> = task.get("title")?;
        println!("{} (deleted: {})", title.unwrap_or(""), task.deleted());
    }
    Ok(())
}
```

A field you never wrote reads as `None`. A deleted object is still read by its id, so you can show it or restore it.

## 6. Query through an index

A query reads a declared index: the rows with given values for its leading fields, in index order, a page at a time. There is no other query, so no read can scan a whole table.

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data")).await?;

    let open = db.index("tasks", "byStatus")?.where_eq(["open"]).take(20);
    let mut page = db.find(&open).await?;
    loop {
        for task in &page.items {
            println!("[ ] {}", task.get::<&str>("title")?.unwrap_or(""));
        }
        match page.cursor {
            Some(cursor) if page.has_more => {
                page = db.find(open.clone().after(cursor)).await?;
            }
            _ => break,
        }
    }
    Ok(())
}
```

`db.find` reads every space of the database. An index declared with `scope: "space"` reads one space at a time, through `space.find`.

## 7. Follow a query

A subscription gives the query's page at once, and again after every write that touched the collection, whether it came from this device or from sync.

```rust no_run
use futures_util::StreamExt;
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data")).await?;

    let open = db.index("tasks", "byStatus")?.where_eq(["open"]).take(50);
    let mut pages = db.subscribe(open);
    while let Some(page) = pages.next().await {
        println!("{} open tasks", page?.items.len());
    }
    Ok(())
}
```

Drop the stream to stop following.

## 8. Two devices through a relay

The relay stores and forwards changes. It holds them encrypted and cannot read them. Run the local relay from the clone, and let the laptop's account create spaces on it. The relay names the account by the laptop's invitation, which the next program prints on any device, so no key is shown:

```sh
cargo run -q -p ncdb-relay-server --bin ncdb-relay -- \
  --database relay.sqlite --listen 127.0.0.1:7700 \
  --allow-invitation "ncdb-invite-1:…"
```

The local relay is for development and small setups. The same relay core also runs serverless on AWS, with DynamoDB and S3: the function is [crates/ncdb-relay-lambda](../crates/ncdb-relay-lambda/README.md) and its infrastructure a CDK app in [infra/aws](../infra/aws/). [The relay](https://nocentraldb.io/docs/concepts/relay/) says what either one sees.

Each device opens its own database with the relay's URL. The SDK syncs in the background and keeps working offline. On the phone, print its invitation. It holds the device's public keys and its account's fingerprint, and no secret, so send it any way you like:

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let options = OpenOptions::new(&lock)
        .path("phone")
        .relay("ws://127.0.0.1:7700");
    let db = Db::open(options).await?;
    let invitation = db.invitation().await;
    println!("{invitation}");
    println!("fingerprint: {}", invitation.fingerprint());
    Ok(())
}
```

On the laptop, add the phone to a space. The first time, the phone's account is new to the laptop: a person compares the fingerprint on both screens, the way messaging apps compare safety numbers, and only then does the app pass it. Then the laptop writes a task for the phone and waits until the relay holds it:

```rust no_run
use nocentraldb::{AddMember, Db, Invitation, OpenOptions, Role, SpaceId, Value};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let options = OpenOptions::new(&lock)
        .path("laptop")
        .relay("ws://127.0.0.1:7700");
    let db = Db::open(options).await?;
    let space: SpaceId = std::env::args().nth(1).ok_or("a space id")?.parse()?;
    let invitation: Invitation = std::env::args().nth(2).ok_or("an invitation")?.parse()?;

    // Only after a person compared this fingerprint with the phone's.
    let confirmed = invitation.fingerprint();
    let project = db.spaces().get(space).await?;
    let notice = project
        .members()
        .add(
            &invitation,
            AddMember {
                role: Role::Writer,
                fingerprint: Some(confirmed),
            },
        )
        .await?;
    println!("{}", notice.text);

    // A write resolves on the device; this waits until the relay holds it.
    let written = project
        .create(
            "tasks",
            [("title", Value::from("Shared with the phone")), ("status", "open".into())],
        )
        .await?;
    db.sync().confirmed(written.change).await;
    println!("{:?}", db.sync().current());
    Ok(())
}
```

`members.add` returns a notice. Its text says what the call does not do: here, that the new member reads the whole history of the space. The phone receives the space at its next sync, and a subscription on the phone shows the laptop's writes as they arrive.

`db.sync().current()` reports the connection, how many of this device's changes the relay has not confirmed, and the last error of syncing. `space.status().current()` reports what a space holds that a read does not show, such as changes that wait for a newer version of the app.

## 9. Pair a second device of your own account

A person's devices share one account. The account key stays on the person's devices. A new device opens its database for pairing and shows its invitation, as a QR code or text:

```rust no_run
use nocentraldb::{Db, OpenOptions, PairingAnswer};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("tablet").pairing()).await?;
    println!("{}", db.invitation().await);

    // The answer the laptop shows, once it paired this device.
    let answer: PairingAnswer = std::env::args().nth(1).ok_or("an answer")?.parse()?;
    for notice in db.account().complete_pairing(&answer).await? {
        println!("{}", notice.text);
    }
    Ok(())
}
```

A device that holds the account key pairs it, after a person scanned its code or compared its fingerprint on both screens. The answer carries the account key, sealed so that only the new device opens it:

```rust no_run
use nocentraldb::{Db, Invitation, OpenOptions, PairKind};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("laptop")).await?;
    let invitation: Invitation = std::env::args().nth(1).ok_or("an invitation")?.parse()?;

    let paired = db.account().pair(PairKind::Device, &invitation).await?;
    println!("{}", paired.answer);
    println!("added to {} spaces", paired.added.len());
    Ok(())
}
```

The laptop adds the new device to every space where it is an admin. `paired.ask_admins` lists the spaces whose admins your app asks to add it.

## 10. Keep the recovery code

The first open of an account creates its recovery code: twelve words. They restore the account if every device is lost. The SDK hands them to your app until the person proves they stored them, by typing two of the words back, then forgets them for good. `challenge()` names the two positions, which the SDK picked at random:

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("laptop")).await?;
    if let Some(code) = db.account().recovery_code().await? {
        println!("Write these words down: {}", code.words().join(" "));
        // Later, once the words are hidden: ask for two of them back.
        let [first, second] = code.challenge();
        let mut typed = [String::new(), String::new()];
        for (position, answer) in [first, second].iter().zip(typed.iter_mut()) {
            println!("Word {position} of your recovery code:");
            std::io::stdin().read_line(answer)?;
        }
        code.confirm([&typed[0], &typed[1]]).await?;
    }
    Ok(())
}
```

Letter case and spacing do not matter. A word that does not match fails with `InvalidValue`, which names its position but never a word. The SDK keeps the code, so the person can look again and retry.

The code prints as `RecoveryCode(redacted)`, so it never reaches a log by accident. On a new device, open a new database with `.recover("twelve words …")`, or open with it a database that waits to be paired, when the person has no device of the account at hand: it drops the member key drawn for the pairing and recovers onto that database. It keeps the account's fingerprint, and the other members add the device to their spaces again.

Recovery restores the account, not its spaces. The relay holds only ciphertext, so a space comes back only when another of its members adds the new device. A space whose only member was the lost device is lost for good. The space's status says when this device is that only member, so your app can warn the person:

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("laptop")).await?;
    let project = db.spaces().create().await?;
    if project.status().current().only_member {
        println!("Only this device holds this space. Losing it loses the space.");
    }
    Ok(())
}
```

`only_member` turns false once a second member joins the space and true again when it leaves or is removed; `space.status().subscribe()` follows it. To keep a space safe, add a second member: another person, or an agent that runs elsewhere. A second device of your own account counts too: pairing adds it to every space this device administers (step 9).

## Where to go next

- [apps/tasks-rust](../apps/tasks-rust/README.md) runs all of this from the command line, with a test that runs two devices end to end.
- [apps/tasks-rust-browser](../apps/tasks-rust-browser/README.md) runs the same calls from an app's own crate in a browser, on wasm32. It opens its database on OPFS with `OpenOptions::browser("tasks")`, so a reload keeps the device, and runs in one tab at a time.
- [RFC 0009](rfc/0009-sdk-api.md) describes every call, error and report.
- [The FAQ](faq.md) answers what the relay sees, how conflicts merge and how the schema changes.
