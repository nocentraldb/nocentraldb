---
type: internal
tickets: [NOC-853]
components: [core, sdk-rust]
---
The worker bridge and a Tauri app's core answer the stored-file calls the TypeScript SDK needs, and find a file through the view's file references, so its key never reaches the page.
