---
type: fix
tickets: [NOC-1053]
components: [core, sdk-rust, sdk-ts]
introduced: 0.2.0
---
## Symptom
A first document from Markdown, `nc.richText.fromMarkdown` or `RichText::from_markdown`, that holds HTML, such as an HTML comment at the top of a generated file, was refused with `invalidValue` and the message "the value does not fit the field body of tasks", which did not say what did not fit.

## When
Whenever the Markdown held HTML the core does not write: an HTML comment, `<!-- … -->`, or any HTML tag but an empty tag of a node the field's vocabulary declares.

## Cause
The core refuses HTML in a first document, as decided, but reported only that the Markdown was refused, not why.

## Fix
The refusal now names the HTML and the line it starts on, for example "the value does not fit the field body of tasks: HTML is not written (an HTML comment at line 1)", or "(an HTML tag at line 5)". The error stays `invalidValue`, and the Markdown is still refused: an HTML comment is not written. Markdown refused for another reason, such as an image, keeps the message without a reason.
