---
type: fix
tickets: [NOC-940]
introduced: 0.1.0
components: [sdk-ts]
---
## Symptom

A choice, or a set of choices, holding an option the app's `model.lock.json` does not list read as `null` in the TypeScript SDK, and the set left the option out. The type said `nc.Unknown`, `{ unknown: rawValue }`, and the app never got it.

## When

When a newer version of the app added an option to a choice, wrote it, and an older version of the app read the object, natively or in a browser.

## Cause

The core kept the option as written, but the read dropped every value the reader's lock does not allow before it reached the TypeScript SDK.

## Fix

The TypeScript SDK reads such an option as `{ unknown: "shipped" }`, in a choice and among the elements of a set of choices, as RFC 0005 says. Nothing on disk or on the wire changes. The Rust SDK still reads the choice as unset and leaves the option out of a set, until it has a public form for an unknown option.
