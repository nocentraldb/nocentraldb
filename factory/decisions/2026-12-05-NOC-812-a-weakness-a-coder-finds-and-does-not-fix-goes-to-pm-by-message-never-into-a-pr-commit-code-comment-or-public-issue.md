# 2026-12-05 · NOC-812 · A weakness a coder finds and does not fix goes to pm by message, never into a PR, commit, code comment or public issue

- Decided by: Carsten, by merging the pull request that adds this file (NOC-812)
- Why: a public pull request, commit or issue that describes an unfixed weakness puts every user at risk before a fix exists; `.github/SECURITY.md` already asks outside reporters to report privately, and the factory's own agents had no such rule
- Instead of: describing the weakness in the PR's Security considerations section or in a follow-up issue
- Topics: factory, security, pull-requests

A coding agent that finds a weakness and does not fix it in its pull request sends it to pm by message. It never writes it into a pull request, a commit message, a code comment or a public issue. pm decides privately with the owner how it is handled. A pull request's Security considerations section states only what the change means for users' data and keys. The PR template says the same, and points outside contributors to `.github/SECURITY.md`.
