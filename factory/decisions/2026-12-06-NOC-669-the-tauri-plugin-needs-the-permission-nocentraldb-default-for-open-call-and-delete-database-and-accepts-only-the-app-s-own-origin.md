# 2026-12-06 · NOC-669, NOC-751 · The Tauri plugin needs the permission nocentraldb:default, which allows open, call and delete_database, and accepts only pages of the app's own origin

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q7 A), and 2026-12-02, on NOC-751 (Q7, comment 3532a401), which put the command `delete_database` into `nocentraldb:default`; recorded as one decision on NOC-707
- Why: every page that can call the plugin reads every space of the app, so the boundary is which pages can call it. The permission `nocentraldb:default` allows `open`, `call` and `delete_database`, granted per window in a capability; `nocentraldb:allow-delete-database` names the delete alone. `open` refuses a page not of the app's own origin, its bundled frontend or the `devUrl` of a development build, whatever a capability says, since a remote page can change without a release. There is no option to allow a remote page; one can be added later without breaking anything.
- Instead of: a builder option that allows named remote origins (NOC-669 Q7 B); keeping `delete_database` out of the default permission.
- Topics: tauri, rfc-0020, security
- Supersedes: 2026-11-29-NOC-669-the-tauri-plugin-needs-the-permission-nocentraldb-default-and-accepts-only-pages-of-the-app-s-own-origin.md
