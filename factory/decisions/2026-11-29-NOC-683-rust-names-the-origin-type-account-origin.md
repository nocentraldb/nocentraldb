# 2026-11-29 · NOC-683 · Rust's Account::origin() returns Option<AccountOrigin>, re-exported at the crate root, and TypeScript keeps the union inline

- Decided by: Carsten, 2026-11-29, on NOC-683 (Option A)
- Why: `nocentraldb::Origin` already names whose change a fold folded (RFC 0009, "Subscribe"), so the origin of an account needs another name. `AccountOrigin` is `#[non_exhaustive]`, with the variants `Created`, `Paired` and `Recovered`, and `as_str()` gives the names TypeScript reads. TypeScript exports no named type; `db.account.origin` is `"created" | "paired" | "recovered" | null`.
- Instead of: renaming the subscription's `Origin`, which breaks a shipped name; the type only under a module path, such as `account::Origin`, where a glob import would clash with the other one.
- Topics: rfc-0009, accounts, public-names, sdk-rust
