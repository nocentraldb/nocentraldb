# 2026-11-30 · NOC-704 · `ncdb model check --against` compares two locks by the core's successor rule and reads no schema

- Decided by: Carsten, 2026-11-30, option A on NOC-704; the wording below by the coding agent (NOC-704)
- Why: a CI step must pass exactly when a pull request's lock is an additive change of the base branch's, whatever the schema says. The command applies `ncdb_core::model_lock::check::successor`, the rule `ncdb model build` applies against the previous lock and the SDK applies on the device, to the two locks as written; both must be locks `ncdb model build` wrote (the hash matches). A pass prints the build's report of the change, ending in the `additive` line; a refusal prints the `refused, the change is not additive` line with each refusal and exits with 1. The new lock is the path after the base lock, else `--lock`; naming both is a usage error. `--model` is accepted and ignored. A missing base lock has its own text, since "run ncdb model build" does not fix it.
- Instead of: a new subcommand such as `ncdb model diff` (B), or no CLI change, with apps running `ncdb model build` over a copy of the base lock (C).
- Topics: cli, model, rfc-0005
