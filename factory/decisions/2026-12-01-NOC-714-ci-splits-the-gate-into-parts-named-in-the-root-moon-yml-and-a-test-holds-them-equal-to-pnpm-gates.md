# 2026-12-01 · NOC-714 · CI's parts of the gate are named in the root moon.yml, and a test holds them equal to `pnpm gates`

- Decided by: coding agent (NOC-714), carrying out the owner's choice on NOC-714 to split the gate into three parallel CI jobs
- Why: each part is a `pnpm gates:<part>` script over no-op tasks of the root project (`repo:gates-core-native`, `repo:gates-core-wasm`, `repo:gates-core-other`) plus `:gates` of every other project, so ncdb-core's own `gates` and `pnpm gates` stay as they were. The tasks sit in the root `moon.yml` because a change under `crates/ncdb-core/` starts the relay deploy on `main`. `scripts/ci-gates-split.test.mjs` asks moon which tasks each part runs and fails unless the three together run exactly what `pnpm gates` runs, so a gate task added later cannot fall out of CI unnoticed.
- Instead of: part tasks in `crates/ncdb-core/moon.yml` (a CI-only change would deploy the relay, and the owner reviews every change there), a part that lists every project's `gates` by name (it would need an edit for each new project), or a workflow that lists moon targets itself (no test could compare it with `pnpm gates`).
- Topics: ci, gates, moon
