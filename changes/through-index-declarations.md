---
type: breaking
tickets: [NOC-570]
components: [core, sdk-ts]
---
## Problem

An index through a reference adds to two declarations. `ncdb_core::model_lock::Refusal` gains `ThroughNotReference`, `ThroughUnknownField`, `ThroughTypesDiffer` and `ThroughTwoSteps`, the lock check's refusals of a through field. In the TypeScript SDK, the type of an `nc.ref` field carries the collections it names, and a collection's type carries the model it is part of, so that a query types a through field and `$targets`.

## Use

Models without a through field build, check and type as before.

## Migration

A `match` on `Refusal` handles the four new variants. TypeScript code that names the type of an `nc.ref` field or of a collection through `nc.model`'s return type, rather than inferring it, takes the new type parameters; code that infers them changes nothing.
