---
type: fix
tickets: [NOC-1052]
components: [core]
introduced: 0.2.0
---
## Symptom
An agent's anchored edit on a rich-text field that holds a table was refused with `anchorInsideMarkup` when its quote ended at a table's closing pipe: a quote of the whole document that ends with a table, of the whole table, of one row, of the header row, or of a cell with its pipes, such as `| First |`.

## When
Whenever a quote ended at the `|` that closes a row or a cell of a table, or at the end of a table. A quote that ended in a cell's text, or in a block after the table, was edited.

## Cause
The lookup counted where a table, a row and a cell start as a place a quote may end, but not where they end, so an end on a closing pipe counted as inside markup.

## Fix
The ends of a table, its header row, its rows and its cells count as places a quote may start or end, as their starts do. A quote that ends inside the line under the header, such as `| ---`, is still refused with `anchorInsideMarkup`.
