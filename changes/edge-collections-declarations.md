---

type: breaking
tickets: [NOC-569]
components: [core]
---

## Problem

Edge collections add to three declarations of `ncdb-core`: `model_lock::Collection` and `model_lock::DraftCollection` gain the field `edge`, `view::Model` gains `edges`, and `model_lock::Refusal` gains `EdgeEndNotReference`, `EdgeEndTwice`, `EdgeEndIndex`, `BecameEdge` and `EdgeEndsChanged`.

## Use

Locks without an edge read, build and fold as before; `edge` is `None` and `edges` is empty for them.

## Migration

A struct literal of `Collection`, `DraftCollection` or `view::Model` sets `edge: None` or `edges: Default::default()`, or ends in `..Default::default()`; a `match` on `Refusal` handles the five new variants.
