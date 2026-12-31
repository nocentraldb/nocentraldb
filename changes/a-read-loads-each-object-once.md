---
type: fix
tickets: [NOC-1104]
introduced: 0.6.0
components: [sdk-rust, sdk-ts]
---
## Symptom
Reading objects took almost twice as long as it needed to: a page of 1,000 objects of an index took about 41 ms on a native device, or 48 ms with personal fields.

## When
Every read of objects, through an index, `get` or `subscribe`, in every collection.

## Cause
To know the person an object stands for, the SDK loaded each object's row from the local view a second time after reading it.

## Fix
The SDK takes the person from the row it loaded once. The same page reads in about 23 ms, or 28 ms with personal fields.
