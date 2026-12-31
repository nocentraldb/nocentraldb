# Pair a device

A person's devices share one account. A new device joins the account by **pairing**: a device that is already part of the account confirms it, signs its certificate and hands it the account key, sealed so that only the new device opens it. Once paired, the new device joins every space where a device of the account is an admin, and the person finds their data on it ([RFC 0010, "Adding a device or an agent to an account"](rfc/0010-accounts.md#adding-a-device-or-an-agent-to-an-account)).

This guide walks pairing end to end, in a browser and in a Tauri app with the TypeScript SDK, and natively with the Rust SDK. It assumes you have an app that opens a database and syncs it with a relay, as [Getting started in the browser](getting-started-browser.md) builds one. [Spaces and invitations](spaces-and-invitations.md) covers pairing an agent into chosen spaces, and the two codes that pair without a relay.

## The two devices

Two devices take part in every pairing:

- **The account's device** is any device of the account that holds the account key and syncs with the relay, such as the desktop where the person signed up. It confirms the new device.
- **The new device** is a database opened for pairing: it has a member key of its own and no account yet. Once paired, it is a device of the account like the first.

The relay passes their messages through the account's **pairing mailbox**, and learns neither the account key nor which device the person chose ([RFC 0019](rfc/0019-pairing-through-the-relay.md)). The new device needs the account's **identity**, `db.account.identity` on the account's device, a public string of 64 hexadecimal digits. NoCentralDB has no directory that finds an account, so your app gives the new device the identity: from a code the account's device shows, or from your backend.

## Choose a way in

There are three equal ways in. Pick by which device has a camera that can read the other's screen:

| The person has | The new device | The account's device | Way |
|---|---|---|---|
| A paired desktop and a new phone | Scans the desktop's code, shows two words | Shows a code with the identity, takes the two words | [The new phone scans the paired desktop](#the-new-phone-scans-the-paired-desktop) |
| A paired phone and a new desktop | Shows its invitation as a code | Scans it | [The paired phone scans the new desktop](#the-paired-phone-scans-the-new-desktop) |
| Two devices without a camera | Shows two words | Takes the two words | [Typed words without a camera](#typed-words-without-a-camera) |

In each, the person confirms with their own eyes that the device in their hand is the one that joins: either the account's device scans the new device's screen, or the person types two words from the new device's screen into the account's device. All three need an app that knows the person's account on the new device, from a sign-in; an app without one pairs with the two codes of [Spaces and invitations](spaces-and-invitations.md#add-your-own-devices-and-agents).

## Open the databases

On the new device, open a database **for pairing**, with a relay. In a browser, give it a name of its own, so that the app can delete it when the person gives up:

```ts model.ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  notes: nc.collection(
    { title: nc.string() },
    { indexes: { byTitle: nc.index(["title"]) } },
  ),
});
```

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "joining",
  relay: "wss://relay.example.com",
  pairing: "request",
});
console.log(db.account.identity); // null until it is paired
```

Once paired, this database is the device's database: the app keeps using it under that name.

Three rules hold in a browser:

- **One database of an origin on OPFS at a time.** The browser keeps the storage of every database of an origin in one pool, and the database that is open holds it. A second `nc.open`, in the same page or in another tab of the origin, fails with `storageFailed`, and its text names the database that is open: "the database cannot be opened or deleted: the database "board" of this origin is open, … close it first". Close the app's other database before you open the one for pairing, or pair the app's own database.
- **A database in memory is for tests.** `nc.open({ inMemory: true })` needs no OPFS and opens beside another database, but it is gone when the page goes, and it cannot be moved to OPFS later. A device paired in memory stays a member of the account's spaces after it is gone, so pair a database the app keeps.
- **The new device stays in front.** A hidden page keeps its database for a pairing that waits, up to the 10 minutes a request lives, but a phone may stop running a page in the background. Ask the person to keep the new device's screen open until it is paired. When the page runs again, the SDK asks the relay after its request and picks up an answer that arrived meanwhile.

On the account's device, nothing special is needed: any database of the account that holds the account key and syncs with the relay pairs. Its app follows the requests only while a pairing screen is open, as the next sections show. The relay serves the mailbox once a device of the account followed it: before that, the new device's request fails with `unknownMailbox`.

## The new phone scans the paired desktop

The desktop is paired and its camera cannot read a phone's screen. The desktop shows a code that holds only the account's identity; the phone scans it, asks to join, and shows two words, which the person types on the desktop ([RFC 0019, "In the SDK"](rfc/0019-pairing-through-the-relay.md#in-the-sdk)).

On the desktop, show the identity as a QR code, and follow the requests while the code is shown. Let the person pick the request of the device in their hand: the identity is public, so a request from someone else's device can be in the list too, and only the person knows which one is theirs; the two words then confirm the pick. The listener only shows the list, since it runs again whenever the list changes. One function pairs the request the person picked: it challenges it, asks for the two words, and asks again for a word that does not match while tries are left:

```ts
import { type IncomingPairing, nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "notes", relay: "wss://relay.example.com" });

console.log(db.account.identity ?? ""); // the text to show as a QR code

// Shows the open requests, each with its kind and when it arrived; the
// app calls `pair` with the one the person picks.
const stop = db.account.pairingRequests().subscribe((requests) => {
  for (const request of requests) console.log(request.kind, request.postedAt);
});

const ask = (which: string) => prompt(`The ${which} word on the new device`) ?? "";

/** Pairs the request the person picked, asking again for a word that does not match while tries are left. */
export async function pair(chosen: IncomingPairing): Promise<void> {
  await chosen.challenge();
  const words: [string, string] = [ask("first"), ask("second")];
  for (;;) {
    try {
      const { added } = await chosen.accept(words);
      console.log(`added to ${added.length} spaces`);
      stop();
      return;
    } catch (error) {
      if (
        !(error instanceof nc.Error) ||
        error.code !== "invalidValue" ||
        error.position === undefined ||
        (error.triesLeft ?? 0) === 0
      )
        throw error; // any other error ends this pairing
      words[error.position - 1] = ask(error.position === 1 ? "first" : "second");
    }
  }
}
```

On the phone, scan the code and **check that the identity you read is the account of the person signed in on the phone** before you request pairing. The identity is public, and a code anyone can show carries one: without this check, a code someone else put in front of the camera makes the phone ask to join their account. An app without a sign-in has no account to check the identity against, so it does not offer this way and pairs with the two codes. Then show the two words of `challenged`, and nothing else of the fingerprint:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "joining",
  relay: "wss://relay.example.com",
  pairing: "request",
});

const scanned = prompt("The code the desktop shows") ?? "";
const mine = await (await fetch("/me/account")).text();
if (scanned !== mine) throw new Error("This code belongs to another account.");

const request = await db.account.requestPairing({ identity: scanned });
const { words } = await request.challenged;
console.log(words.join(" ")); // show these two words, in this order
const { notices } = await request.completed;
console.log(notices.map((notice) => notice.text));
```

On the desktop, `challenge()` draws two positions and sends them to the phone, which then shows the words at those positions. The person types them in order, and `accept` checks them: letter case and the spacing around a word do not matter. `nc.fingerprintWordList(position)` gives the 256 words that may stand at a position, for an app that completes what the person types.

## The paired phone scans the new desktop

The phone is paired and the desktop is new. The new desktop waits for an answer from the account and shows its invitation as a QR code; the phone scans it and answers through the relay. The person checks nothing more: the phone's camera read the code from the desktop in front of them. This stops a code scanned by mistake, not one someone planted for a device of their own that also waits: only the person scanning the screen of the device in their hand protects against that.

On the new desktop:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "joining",
  relay: "wss://relay.example.com",
  pairing: "request",
});

const identity = await (await fetch("/me/account")).text();
const wait = await db.account.waitForPairing({ identity });
console.log(String(await db.invitation())); // the text to show as a QR code
const { notices } = await wait.completed;
console.log(notices.length);
```

On the paired phone, after the scan:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({ model, lock, name: "notes", relay: "wss://relay.example.com" });

const text = prompt("The code the new desktop shows") ?? "";
const invitation = nc.invitation(text);
const { added, askAdmins } = await db.account.pairThroughRelay({
  kind: "device",
  invitation,
});
console.log(`added to ${added.length} spaces, ask ${askAdmins.length} admins`);
```

The identity here comes from your backend, since the new desktop has nothing to scan. A wrong identity does no harm: the phone answers only a device that waits for its own account, and otherwise fails with `pairingExpired`, reason `"notWaiting"`.

## Typed words without a camera

When neither device can scan the other, for example two desktops, the new device gets the identity from your backend, as an app whose backend stored `db.account.identity` when the person's first device signed up hands it to a new device after the person signs in there. Then it requests pairing, as the phone above does, and the person types its two words into the account's device. An app with no backend pairs with the two codes of [Spaces and invitations](spaces-and-invitations.md#add-your-own-devices-and-agents).

## In Rust and in a Tauri app

In a Tauri app, the page uses the TypeScript SDK exactly as above; the core runs natively in the app's Rust process ([Getting started in a Tauri app](getting-started-tauri.md)). A native Rust app makes the same calls. The new device opens its database with `.pairing()` and requests pairing:

```rust no_run
use nocentraldb::{Db, OpenOptions};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let options = OpenOptions::new(&lock)
        .path("joining")
        .relay("wss://relay.example.com")
        .pairing();
    let db = Db::open(options).await?;

    let identity = "…"; // scanned, and checked against the signed-in account
    let request = db.account().request_pairing(identity).await?;
    let challenge = request.challenged().await?;
    println!("{}", challenge.words().join(" "));
    let notices = request.completed().await?;
    println!("paired: {} notices", notices.len());
    Ok(())
}
```

The account's device shows the requests, the person picks one, and one function pairs it, asking again for a word that does not match:

```rust no_run
use futures_util::StreamExt;
use nocentraldb::{Db, ErrorCode, IncomingPairing, OpenOptions};

/// Reads a line the person types after `question`.
fn ask(question: &str) -> String {
    println!("{question}");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap_or_default();
    line.trim().to_owned()
}

const FIRST: &str = "The first word on the new device:";
const SECOND: &str = "The second word on the new device:";

/// Pairs the request the person picked, asking again for a word that does
/// not match while tries are left; any other error ends it.
async fn pair(chosen: &IncomingPairing) -> Result<(), nocentraldb::Error> {
    chosen.challenge().await?;
    let mut words = [ask(FIRST), ask(SECOND)];
    loop {
        match chosen.accept([words[0].as_str(), words[1].as_str()]).await {
            Ok(paired) => {
                println!("added to {} spaces", paired.added.len());
                return Ok(());
            }
            Err(error) if error.code() == ErrorCode::InvalidValue && error.tries_left() > Some(0) => {
                let position = error.position().unwrap_or(1);
                words[usize::from(position) - 1] = ask(if position == 1 { FIRST } else { SECOND });
            }
            Err(error) => return Err(error),
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lock = std::fs::read_to_string("model.lock.json")?;
    let db = Db::open(OpenOptions::new(&lock).path("data").relay("wss://relay.example.com")).await?;
    println!("show as a QR code: {}", db.account().identity().unwrap_or_default());

    let account = db.account();
    let mut requests = account.pairing_requests()?.subscribe();
    while let Some(list) = requests.next().await {
        if list.is_empty() {
            continue;
        }
        for (n, request) in list.iter().enumerate() {
            println!("{n}: a {:?} that asked at {:?}", request.kind(), request.posted_at());
        }
        let picked: usize = ask("The number of the request:").parse().unwrap_or(usize::MAX);
        if let Some(chosen) = list.get(picked) {
            pair(chosen).await?;
            break;
        }
    }
    Ok(())
}
```

The other calls have the same shape: `db.account().wait_for_pairing(identity)` and `db.invitation()` on a new device that shows its code, `db.account().pair_through_relay(PairKind::Device, &invitation)` on the device that scanned it, and `decline()` and `withdraw()` as below.

## Keep the list of requests right

- **Follow, do not poll.** `pairingRequests().subscribe(listener)` calls the listener with the open requests at once, and again whenever one arrives or closes; it returns a function that stops. Subscribe once per page while the pairing screen is open, and stop when it closes: the device follows the mailbox only while a listener is there.
- **Any object of a request answers it.** Each call of the listener and each `current()` gives new objects, and every object of the same request challenges, accepts and declines that request. The positions belong to the request, drawn once by `challenge()`.
- **A request leaves the list when it closes.** When the new device withdraws it, when another request of the same new device replaces it, when a device of the account answered, declined or challenged it, and when it lapses, the listener is called without it. A lapse can reach the list up to 5 minutes after the request's `until` on a relay on AWS, so grey a request out once its `until` has passed. `until` is the relay's clock.
- **One device answers a request.** The first device whose `challenge()` the relay takes owns the request; on every other device of the account it leaves the list.
- **A new device holds one request at a time.** When the same database asks again, for example after a reload, its new request takes the place of its open one, and the older one leaves the account's list with the reason `"replaced"`.

## When something goes wrong

Each failure is an `nc.Error` with a `code`; a `pairingExpired` also has a `reason`, and a wrong word a `position` and `triesLeft`.

| Where | What happened | The error | What to do |
|---|---|---|---|
| New device, `nc.open` in a browser | Another database of the origin is open on OPFS | `storageFailed`, naming that database | Close it first, then open again |
| New device, `requestPairing` or `waitForPairing` | No device of the account has followed the mailbox yet, or the relay does not serve the account | `unknownMailbox` | Open the pairing screen on the account's device, then try again |
| New device, `requestPairing` or `waitForPairing` | The identity is not 64 hexadecimal digits | `invalidValue` | Read the code again |
| Account's device, `accept` | Called before `challenge()` resolved | `notAllowed` | Await `challenge()` first |
| Account's device, `challenge` | Another device of the account challenged the request first | `notAllowed` | Nothing: that device pairs it, and the request leaves this list |
| Account's device, `accept` | A typed word does not match | `invalidValue`, with `position` 1 or 2 and `triesLeft` | Ask the person to type that word again |
| Account's device, `accept` | The third pair of words does not match | `pairingDeclined`; the new device's `completed` rejects with `pairingDeclined` | Start again on the new device |
| Account's device, `accept` | The relay refused the answer, because the request is no longer this device's | `pairingDeclined`; nothing is added | Start again on the new device |
| Account's device, `accept` | Adding the new device to a space failed after the relay took the answer | The add's error | Nothing: the SDK adds the device by itself on the next open and the next connection to the relay |
| Account's device, `pairThroughRelay` | The scanned device waits for no answer from this account | `pairingExpired`, reason `"notWaiting"` | Scan the code of the device in the person's hand again |
| Account's device, `pairThroughRelay` | Adding the scanned device failed after the relay took the answer | The add's error | Call `db.account.pair` with the same invitation, without asking the person |
| Either device | The request lapsed after 10 minutes, or the device does not know why it closed | `pairingExpired`, reason `"lapsed"` | Start again on the new device |
| Either device | The new device withdrew it | `pairingExpired`, reason `"withdrawn"` | Nothing |
| Account's device | Another device of the account answered, declined or challenged it | `pairingExpired`, reason `"answered"` | Nothing |
| Account's device | The new device asked again, and the new request took this one's place | `pairingExpired`, reason `"replaced"` | Answer the newer request |
| Either device, in a browser | Another tab took the database over while the call waited | `unavailable` | Read the requests again before you try again |

## When the person gives up

On the new device, withdraw the request, close the database and delete it, so that the next attempt starts fresh. A database waiting to be paired wrote nothing a relay must confirm, so `nc.deleteDatabase` needs no `discardUnconfirmed`. A request that is no longer open, for example after a lapse, rejects the withdrawal with `pairingExpired`, which you can ignore:

```ts
import { nc } from "@nocentraldb/sdk";
import { model } from "../model.ts";

const lock: unknown = await (await fetch("/model.lock.json")).json();
const db = await nc.open({
  model,
  lock,
  name: "joining",
  relay: "wss://relay.example.com",
  pairing: "request",
});
const identity = await (await fetch("/me/account")).text();
const request = await db.account.requestPairing({ identity });

await request.withdraw().catch((error: { code?: string }) => {
  if (error.code !== "pairingExpired") throw error;
});
await db.close();
await nc.deleteDatabase({ name: "joining" });
```

On the account's device, `decline()` refuses a request the person does not recognise: the new device's `completed` rejects with `pairingDeclined`.

## The tests that run these steps

The repository runs each of these steps against a relay:

- `scripts/sdk-browser/pairTwoWords.e2e.test.mjs`: a browser tab requests pairing, a Rust device challenges it and accepts the two words it shows.
- `scripts/sdk-browser/pairOneScan.e2e.test.mjs`: a browser tab waits for pairing, a Rust device pairs it from its invitation.
- `scripts/sdk-browser/pairOwnDatabase.e2e.test.mjs`: a tab's own database for a pending pairing is withdrawn, closed and deleted without `discardUnconfirmed`.
- `scripts/sdk-browser/pairHidden.e2e.test.mjs`: a pairing goes on after its page was hidden and shown again.
- `crates/nocentraldb/src/sync/tests/pairing_requests_list.rs`: a request is answered through any of its objects, and leaves the list when it lapses after the new device went away.
- `crates/nocentraldb/src/sync/tests/pairing_replaced.rs`: a second request of the same database replaces its first.
