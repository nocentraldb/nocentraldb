---
type: fix
tickets: [NOC-1105]
introduced: cycle
components: [sdk-ts]
---
## Symptom
Every call into the core, a read included, read the status of each followed space again. A small `find` with 30 followed spaces took about 280 µs instead of 10 µs on a native device.

## When
In a browser and in a Tauri app, on every call, the more so the more spaces the app follows through `space.status`.

## Cause
The core took its events before and after each call, and each followed status read itself again from the database each time, although nothing had changed.

## Fix
A followed status is read again only after something that may change it ran, or after another handle of the same file committed. A call that changes nothing reads no status: the same `find` takes about 13 µs with 30 followed spaces.
