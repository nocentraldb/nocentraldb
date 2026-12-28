---
type: fix
tickets: [NOC-1057]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

A device that wrote large changes, such as long rich text, stayed behind by them in its space's status for up to 5 minutes after it pushed them: `behind` stayed above 0, so a wait for every space to catch up timed out, though the relay held every change.

## When

When a change of more than about 22 KiB went up through an upload URL, most often for a space the device created or wrote while offline, and nothing else happened on the connection afterwards: no live entry, no local write.

## Cause

The relay hands such a change back as a download link. The session folds what an answer carries only up to the first link and leaves a gap from there, which it pulls at the start of its next round. After the round it waited for the next event, and on an idle connection that was the ping it sends after 5 minutes without a message.

## Fix

A round that leaves a gap is followed by the next round at once, as a round during which the relay added the device to a space already was. That round pulls the gap and fetches its download links, so `behind` reaches 0 right after the push. Nothing on disk or on the wire changes.
