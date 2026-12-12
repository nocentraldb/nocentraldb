---

title: Not built yet
description: What NoCentralDB does not do yet, and the limits a browser copy has.
---

NoCentralDB is a beta, and names and formats can still change before 1.0. This page lists what is not built yet. The [release notes](https://github.com/nocentraldb/nocentraldb/tree/main/release-notes) of each beta say what it added and what it fixed, and name its known issues.

- **Node.js and native mobile apps.** The TypeScript SDK runs in a browser and in a Tauri app's page; on a server or in an agent, use the Rust SDK. The Tauri plugin does not run on Android or iOS yet.
- **Stored files.** A file field holds only inline files of up to 256 KiB; `nc.file()` without `inline: true` declares a stored file, which is not built yet, and `ncdb model build` refuses it.
- **Streams.** Their field type is reserved in the schema and waits for its RFC.
- **Work orders.** Clean-up and maintenance jobs that one member does and another member checks: a second device for a job that can be undone, a second account for one that cannot. The main one is compaction, which moves old history into a signed, encrypted archive so a space's log stays small. None of them runs yet. Erasing a person, which also needs a second account's sign-off, works through its own path, in both SDKs ([Erasing a person](/docs/concepts/erasure/)).
- **Private windows.** A private window of Firefox or Safari has no origin private file system (OPFS), so `nc.open` refuses with `storageUnavailable`. In Chromium's private window the database is deleted when the window closes.
- **A frozen tab in Safari.** On a phone, Safari can freeze a hidden tab before it gives the database's storage back. The visible tab's writes then wait until that tab runs again, and `db.durability` reports `waitingForTab`.

[Browser apps and durability](/docs/browser-durability/) says what a browser copy keeps, and what to tell your users.
