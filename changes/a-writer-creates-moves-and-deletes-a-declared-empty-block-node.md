---
type: feature
tickets: [NOC-903]
components: [core, sdk-rust, sdk-ts]
---
## Problem
A custom block node without content or attributes, such as a marker an app's editor declares, could be kept by an agent's edit but never written: `fromMarkdown` refused its tag with `invalidValue`, and an anchored edit that added, moved or dropped it was refused with `editNotSupported`.

## Use
Declare the node in the field's vocabulary and write its tag on its own, as the Markdown shows it: `nc.richText.fromMarkdown("Intro.\n\n<ownerRules></ownerRules>\n\nOutro.")`, or `RichText::from_markdown` in Rust, writes the node `ownerRules`. In an anchored edit, a replacement may add, move or drop `<ownerRules></ownerRules>`. A tag of a name the vocabulary does not declare, an inline tag, and a tag with attributes or content stay refused, with `invalidValue` in a first document and `editNotSupported` in an edit.
