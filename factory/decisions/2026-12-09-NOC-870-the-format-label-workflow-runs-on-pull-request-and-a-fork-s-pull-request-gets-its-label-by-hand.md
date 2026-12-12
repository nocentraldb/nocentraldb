# 2026-12-09 · NOC-870 · The format-label workflow runs on pull_request, and a fork's pull request gets its label by hand

- Decided by: Carsten (2026-12-09, NOC-870)
- Why: GitHub blocks `pull_request_target` on public repositories by default, so every run of `format-label.yml` ended in `startup_failure`. On `pull_request` the trigger is the same as every other workflow's and no Actions policy changes. The workflow still checks out only the base commit and runs the base's `check-format-files.mjs` on the diff it reads through the API. A fork's pull request gets a read-only token, so its label `format` is set by hand, as for a diff over 10 MiB; the `changes` check still fails a pull request whose label and format changes disagree.
- Instead of: an Actions policy that allows `pull_request_target`, which would have labelled fork pull requests too.
- Topics: factory, format, ci
