# 2026-11-29 · NOC-489 · A move refuses an object with a set plugin field until its plugin defines how its field moves

- Decided by: Carsten (2026-11-29, NOC-489, A)
- Why: a move is meant to keep everything, and a plugin field's read is not a value its plugin's write takes, so refusing is honest (principle 3); the plugin is what knows how its state moves.
- Instead of: dropping the plugin field and reporting it, as createAdHoc counts it (B), or designing the plugin API now as part of the move work (C).
- Topics: moves, rfc-0016, rfc-0011, plugins, errors, rfc-0009

The refusal is `notAllowed` with the text `error.movePluginLater`, and nothing is written. The plugin API that lets a plugin define how its field moves is NOC-692, which RFC 0011 gains later.
