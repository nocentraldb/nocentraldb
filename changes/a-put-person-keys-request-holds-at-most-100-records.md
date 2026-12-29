---
type: fix
tickets: [NOC-1060]
introduced: cycle
components: [sdk-rust, sdk-ts]
---
## Symptom
A device with more than about a hundred person keys to send kept retrying the same request against the AWS relay and never pushed its changes: it connected and went offline again in a loop, with no error in the sync status.

## When
Against a relay on AWS, whenever the person-key records a device puts into one space fill a request with more than 100 records, for example after a bulk import with personal fields.

## Cause
The SDK filled each `put-person-keys` request up to the message size, about 118 records of the usual size, and a relay on AWS writes a request's records in one DynamoDB transaction, which holds at most 100 items: it answered `unavailable`, and the SDK sent the same first request again on every connection.

## Fix
A request now holds at most 100 records as well as fitting into one message. Apps need no change, and the relay needs no update.
