---

type: internal
tickets: [NOC-616]
components: [core]
---

With the cfg `ncdb_rich_text`, a rich-text field folds in stamp order with nothing pending: a structure check parks an update the field's document cannot place, the view folds the field again when an earlier operation arrives, and a rejected change's placeholders take its place in stamp order, for determinism.
