---
type: fix
tickets: [NOC-716]
introduced: 0.1.0
components: [sdk-ts]
---
## Symptom

In a browser, a tab's reads and writes could wait without end. When they finally ran, a tab that opened with another lock than the owning tab's was served, not refused with `modelRefused`.

## When

When a tab owned the database, was hidden and gave the database up, and another tab then opened the database and owned it. The calls of the first tab waited until that owner gave the database up in turn. This happened in Chromium, Firefox and WebKit, whatever lock the second tab opened with.

## Cause

A tab that opens a free database owns it at once and never tells the other tabs. A tab that gave the database up knew no owner, so it only waited for the database's Web Lock. The owner also compared a tab's lock only when it served that tab's `open`, and a tab that gave the database up never sent its `open` to the new owner.

## Fix

A tab that has calls and knows no owner asks the other tabs which one owns the database, and sends its calls there. Every call names the lock its tab opened with, and the owner refuses a call whose lock differs from its own with `modelRefused` and does not run it (RFC 0006, "The browser").
