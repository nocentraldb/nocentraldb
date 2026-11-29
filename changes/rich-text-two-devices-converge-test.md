---
type: internal
tickets: [NOC-647]
components: [core]
---
Tests only: two devices that insert, empty and replace paragraphs of one rich-text field at once converge on every paragraph, natively, on wasm32 and in Chromium, and the state's hand-written encoding folds them exactly as the general encoder did.
