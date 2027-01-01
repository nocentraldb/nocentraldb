---
type: fix
tickets: [NOC-1071]
introduced: 0.4.0
components: [sdk-ts]
---
## Symptom
In a browser, a pairing that waited for the relay ended as soon as the person switched to another tab or app, or the screen locked: `challenged` and `completed` failed with `pairingExpired`, reason `"lapsed"`, and the person had to start pairing again, also with a single tab.

## When
An app in a browser that pairs a new device (`requestPairing`, `waitForPairing`) or answers a request (`challenge`, `accept`) while its page is hidden, even for a moment.

## Cause
A hidden page gave the database up at once, so that a visible tab could take it, and the request of a new device lived only in the core of that page.

## Fix
While a pairing call waits for the relay, the hidden page keeps the database and serves the other tabs, and gives it up once the last pairing call ended, or at the latest 10 minutes after the page was hidden, also when the app asks again after each lapse or the page was frozen past that time; shown again, the count starts anew. Other calls that wait for the relay, such as keeping a stored file, still let a hidden page give the database up. A reload or a closed tab still ends a pairing.
