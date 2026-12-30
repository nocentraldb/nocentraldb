---
type: fix
tickets: [NOC-1086]
introduced: cycle
components: [sdk-ts]
---
## Symptom

A hidden browser tab with a pairing call still waiting could keep the database after its hold was over, the 10 minutes a hidden page keeps it for pairing. A visible tab of the same app then waited until the pairing call ended, or until something else happened in the hidden tab.

## When

Now and then, when the hold's timer fired a millisecond before the page's clock reached the hold's end. It happened more often on a busy machine.

## Cause

When the hold's timer fired, it asked the clock whether the hold was over. Timers count time on a clock of their own, so the answer could still be "not yet". Nothing checked again after that.

## Fix

The fired timer now ends the hold on its own, whatever the clock reads. A page that is frozen past the hold still gives the database up as soon as it runs again, and a page shown and hidden again gets the whole hold anew.
