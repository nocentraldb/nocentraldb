# 2026-11-30 · NOC-685 · The Tauri plugin ships in 0.2.0-beta.1, and pm publishes its crate by hand

- Decided by: Carsten, 2026-11-30, in the pm session: the plugin goes into beta.1, and pm creates the new crate on crates.io.
- Why: `publish-crates` builds every crate it publishes on `ubuntu-latest`, and `tauri-plugin-nocentraldb` needs WebKitGTK there, which the release workflow may not install from apt (NOC-221). So the crate says `publish = false` and CI skips it. pm published the placeholder `0.0.0` from the owner's crates.io access, as the other crates have one, and publishes `0.2.0-beta.1` by hand from the tagged commit once the beta's run has published `nocentraldb 0.2.0-beta.1`. A follow-up ticket moves the crate into `publish-crates` and configures its trusted publisher.
- Instead of: installing WebKitGTK from apt in `publish-crates`, which the workflow gate refuses; or leaving the plugin out of beta.1, which leaves Tauri apps without the crate on crates.io until beta.2.
- Topics: release, tauri, crates-io
