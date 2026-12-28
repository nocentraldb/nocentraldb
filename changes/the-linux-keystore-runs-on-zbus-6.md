---
type: fix
tickets: [NOC-408]
introduced: 0.1.0
components: [sdk-rust]
---
## Symptom

On Linux, `nocentraldb` brought `zbus` 5 and its crates `zvariant`, `zbus_names` and `zvariant_derive` 5 into every app that embeds it. An app whose dependency policy refuses those crates could not take the SDK without an exception of its own.

## When

In every Linux build of an app that depends on `nocentraldb`, since the SDK keeps its keys in the Secret Service.

## Cause

The SDK reached the Secret Service through `zbus-secret-service-keyring-store` 1.0.1, which is built on `secret-service` 5 and `zbus` 5, and no release of that store is on `zbus` 6 yet.

## Fix

The SDK carries the store of that crate's upstream change to `secret-service` 6 and `zbus` 6, and depends on `secret-service` 6.0.0 and `zbus` 6.9.0; `zbus` 5 is gone from its dependencies. A database's entry in the Secret Service stays as it was, under the service `nocentraldb` with the database's directory as its user, so an existing device keeps its keys and nothing needs to be done.
