---

title: Set up a relay
description: Run a relay on your own machine for development, or on AWS for your app.
---

A relay stores the encrypted changes of every space and hands them to the other members. It holds no keys, so it cannot read them ([The relay](/docs/concepts/relay/) says what it does see). A database needs a relay only to sync with other members: without one, it works on its own device. The relay comes in two forms with the same relay core, so both make the same checks: `ncdb-relay` on SQLite, and serverless on AWS.

## Run one locally

`ncdb-relay` keeps the spaces' logs in one SQLite file. Install it from crates.io:

```sh
cargo install ncdb-relay-server --version 0.5.0-beta.2
```

The relay creates a space only for an account it knows. Start it with the database file and the invitation of a member of your account: its text, `String(await db.invitation())`, which holds public keys and never a secret:

```sh
ncdb-relay --database relay.sqlite --allow-invitation "ncdb-invite-1:…"
```

It prints `ncdb-relay listening on ws://127.0.0.1:7700` and serves until it is stopped. Open each member's database with its URL:

```ts
const db = await nc.open({ model, lock, relay: "ws://127.0.0.1:7700" });
```

- **`--allow-invitation`** names an account by one of its members' invitations; give it once per account. `--allow-account` names one by its key, as 64 hexadecimal digits.
- **`--admission-key`** lets an app with open signup admit its own users without listing them: its backend signs an admission for each user, and the relay takes the admissions that verify under this key's public half. [Spaces and invitations](/docs/guides/spaces-and-invitations/) shows the backend's side.
- **`--listen`** is the address to serve on, `127.0.0.1:7700` unless you give another. It must be a loopback address, because the relay serves plain `ws://`. A member on another machine reaches it through a TLS proxy on the same host, such as Caddy, as `wss://relay.example.com`.

The [relay server's README](https://github.com/nocentraldb/nocentraldb/blob/main/crates/ncdb-relay-server/README.md) lists every option, the proxy's configuration, and a test relay for your app's own tests.

## Run it on AWS

On AWS, the relay runs serverless, on a WebSocket API with a Lambda function, DynamoDB and S3. It is the CDK construct `Relay`, which you put into a stack of your own app, in your own AWS account. There is no npm package and no prebuilt function: your CI checks out NoCentralDB at a release tag, builds the function with cargo-lambda, and imports the construct from the checkout.

[Use the relay in your own stack](https://github.com/nocentraldb/nocentraldb/blob/main/docs/relay-deploy.md#use-the-relay-in-your-own-stack) walks through those steps, with what the construct takes: the accounts it allows, your app's admission keys, and how long it keeps connection records and logs. The same guide says how to protect the endpoint and what the relay logs.
