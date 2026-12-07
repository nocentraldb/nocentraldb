---
type: feature
tickets: [NOC-695]
components: [core, sdk-rust, sdk-ts]
---
## Problem
An agent's anchored edit that wrote a mention or a hard break in the middle of a run of text, such as `Ask about it.` into `Ask @Siggi about it.`, was refused with `editNotSupported`.

## Use
Quote the text on one side of where the mention goes, up to the start or the end of the run, and the edit goes through: `{ quote: "Ask about", replacement: "Ask [@](ncdb:<space id>/<object id>) about" }`. The core rewrites only the characters on the quoted side of the mention; a quote whose text on both sides reaches outside it stays refused with `editNotSupported`. Editing inside a tag, and HTML in a replacement that is no tag kept from the quote, stay refused with `editNotSupported`.
