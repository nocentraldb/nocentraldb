---
type: fix
tickets: [NOC-1099]
introduced: 0.7.0
components: [sdk-rust, sdk-ts]
---
## Symptom
Reading objects took three to four times longer per object than in 0.6: a page of 1,000 objects of an index took about 250 ms on a native device instead of about 70, in every read after an open, with or without a relay. In a browser, reads were about 1.5 times slower. Writes were not slower.

## When
Every read of objects, through an index, `get` or `subscribe`, since 0.7.0.

## Cause
To know whether a stored file lies in this database, the SDK derived the database's member id from its key for every field of every object it read: two elliptic-curve multiplications per field, whether the field held a stored file or not.

## Fix
The SDK derives the member id and the member's public keys once, when the database opens, and reads them from there. A page of 1,000 objects of ten fields reads in about 55 ms again on the machine that measured 365 ms before.
