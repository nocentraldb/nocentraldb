---
type: fix
tickets: [NOC-742]
introduced: 0.1.0
components: [core, sdk-rust, sdk-ts]
---
## Symptom
In the browser, once a space held a provisional erasure, the next `db.erase` took seconds, up to about 25 s, and a third one could never return. Every other call of the database waited behind it. In Rust, a `space.status().subscribe()` stream yielded a new status every millisecond for as long as an erasure in the space was provisional.

## When
A space whose members all belong to one account, so its erasures are provisional for 7 days, on any database that follows the space's status. In the browser the SDK always follows it, and how long a call waited depended on the page's load: a test runner's page, such as Vitest's browser mode, or a busy CI machine, made it worse.

## Cause
A provisional erasure's `age` grows with the clock, and the space status counted that growth as a change. The core's event loop in the browser worker then sent a new `spaceStatus` event every time it looked, without end, and answered the calls queued behind it only when it caught a moment in which the clock had not moved. The Rust status stream yielded on the same comparison.

## Fix
A space status is new only when something in it changes besides an erasure's age. The status a follower is given still carries the age as of then, and `space.status.current()` gives the age as of now, in Rust and in TypeScript. What an erasure does is unchanged.
