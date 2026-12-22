---
type: fix
tickets: [NOC-1022]
introduced: 0.1.0
components: [relay]
---
## Symptom
A device that connected to the relay at the moment another member added it to a space did not get that space: neither the relay's first message after sign-in nor a later notice named it, so the device did not sync the space until it connected again.

## When
The add reached the relay while the device was still signing in, between the relay's read of the device's spaces and the moment it started telling that connection about new ones. This happens more often under load, as when a second device joins an account while the first one shares a space with it.

## Cause
The relay server and the AWS relay read the member's spaces before they registered the connection for notices. An add that landed in between came too late for the read and too early for the notice.

## Fix
The AWS relay registers the connection before it reads the member's spaces. The relay server reads them again once the connection is registered, and tells the device about each space the first read missed. A space added right at that moment may be announced twice. The SDK ignores the second notice.
