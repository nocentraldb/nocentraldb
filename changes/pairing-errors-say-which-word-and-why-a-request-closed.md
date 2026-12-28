---
type: breaking
tickets: [NOC-1039, NOC-1035]
components: [sdk-rust, sdk-ts]
---
## Problem
A pairing error told the app what went wrong only in its message. A wrong typed word named the first or the second word in text, and the app had to count the tries left itself; `pairingExpired` came from four causes, so the app could not tell the person what to do.

## Use
A wrong word's `invalidValue` carries `position`, the first word that does not match, and `triesLeft`, the pairs of words still allowed; every `pairingExpired` carries `reason`:

```ts
try {
  await request.accept(words);
} catch (error) {
  if (error instanceof nc.Error && error.code === "invalidValue" && error.position) {
    showWrongWord(error.position, error.triesLeft);
  } else if (error instanceof nc.Error && error.code === "pairingExpired") {
    // "lapsed" | "withdrawn" | "answered" | "notWaiting", each with a message that says what to do
    showClosed(error.reason, error.message);
  } else throw error;
}
```

In Rust, `Error::position()` and `Error::tries_left()`, each an `Option<u8>`, and `Error::reason()`, an `Option<&'static str>` with the same four strings. `"answered"` also covers a request another device of the account declined or took; `"lapsed"` also covers one whose end the device does not know.

## Migration
No code needs to change: every call that compiled before still compiles, and the error codes are the same. The API report lists the change as breaking because `NcError`'s constructor gained an optional fifth parameter, which changes the line that declares it.
