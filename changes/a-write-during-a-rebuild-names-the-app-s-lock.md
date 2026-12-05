---
type: fix
tickets: [NOC-779]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

A change written by an app that opened its database with an older `model.lock.json`, while the view still rebuilt from a newer one, named the newer lock's model version as its writer's model (payload key 64), not the app's own.

## When

After a rollback of the app to an older version, or in the browser when a tab with the older lock takes the database over from a tab with the newer one, for every write until the view's rebuild by the older lock finished.

## Cause

The SDK took the writer's model of a change from the model the app read the view by. While a rebuild runs, that model is the one the serving tables were folded by, narrowed to the app's lock, and it kept the newer lock's version.

## Fix

Every change the app writes names the lock the app opened the database with, as RFC 0002, "The writer's model", says. Other members then count the right model version for changes they park.
