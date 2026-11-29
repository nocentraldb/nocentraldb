---

type: fix
tickets: [NOC-562]
introduced: cycle
components: [sdk-rust, core]
---

## Symptom

After `Space::move_objects` moved an object from space A to B and back to A, A still read it as a trace that had moved to B, with no fields, and a write to it there was refused with `Moved`.

## When

On every move back into a space that holds the object as the trace of an earlier move.

## Cause

The move back wrote the create in A but never set A's move to `null`, as RFC 0016 ("Moving back, and moving again") says it must.

## Fix

The move back sets A's move to `null` in the same change as the create, and writes the values as the difference to what A held when the object moved. A reads the object live again, as B read it: a field cleared or a set element removed in B stays so, and a value written before the first move shows no conflict. An edit made in A after the first move, which the move did not see, stays a concurrent write, readable as a conflict. A database that opens after a move back stopped before its create no longer moves the live object away.
