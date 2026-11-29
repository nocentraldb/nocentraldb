# 2026-11-29 · NOC-669 · The Tauri plugin needs the permission nocentraldb:default and accepts only pages of the app's own origin

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q7 A)
- Why: every page that can call the plugin reads every space of the app, so the boundary is which pages can call it. The permission `nocentraldb:default` allows `open` and `call`, granted per window in a capability. `open` refuses a page not of the app's own origin, its bundled frontend or the `devUrl` of a development build, whatever a capability says, since a remote page can change without a release. There is no option to allow a remote page; one can be added later without breaking anything.
- Instead of: a builder option that allows named remote origins (B).
- Topics: tauri, rfc-0020, security
