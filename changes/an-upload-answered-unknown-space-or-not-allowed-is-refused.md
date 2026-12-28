---
type: fix
tickets: [NOC-1058]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

A large change, one that goes up through an upload, stayed unconfirmed when the relay answered its upload with `unknown_space` or `not_allowed`: the push of its space stopped there, or the connection ended. The same change pushed inline was counted as refused, so an app that discards refused changes kept it.

## When

When a device pushed a change larger than one message to a space the relay does not know (`unknown_space`), or whose upload the relay answered with `not_allowed`.

## Cause

The SDK recorded a refused upload only for `too_large`. It handled every other error of the upload as an answer to the push, which ends the push without recording the change.

## Fix

An upload answered with `unknown_space` or `not_allowed` is recorded as refused, with that code, exactly as an inline push with that answer is: it counts in `refused` and in the durability, and the space's push goes on with its next change.
