## Format change

<!-- Does this change what is stored (on a device, on the relay, in DynamoDB) or what is sent (a frame, a message)? If not, keep the line "No format change." and delete the box. -->
<!-- If it does, CI gives the pull request the label `format` (scripts/lib/format-files.mjs lists the files). Delete "No format change." and fill in the box, in a few plain words, no code. The pull request then holds only the format change, its migration and its tests; the code that uses the new format comes in a pull request of its own. -->

No format change.

> **Today:** what is stored or sent now.
> **Afterwards:** what is stored or sent after this change.
> **Old data and old clients:** whether data written before, and apps and relays that have not updated, still work, and what they see.
> **Rollback:** how to go back, and what happens to data written in the new format.

## Summary

<!-- Short and to the point: the goal of this change, and how it reaches it. Write for a reader who knows nothing about it yet; link documents where they help, but do not assume the reader has read them. -->
<!-- Then the issue or RFC section it answers, e.g. "Closes #123" or "RFC 0001, Where we want your advice, point 2". A pull request without one is closed unless it is a typo fix. -->
<!-- A change to an RFC adds a decision file whose topics name the RFC (rfc-NNNN). One that decides nothing, such as a typo, a link or a wording that says the same, says why instead, on a line of its own that starts with "RFC-change:" and the reason (docs/rfc/README.md, "How a decided RFC changes"). -->

## How it is implemented

<!-- The approaches you took, and why where it is not obvious. Then the affected packages or components, e.g. "Affected: crates/ncdb-core, packages/sdk, docs". No list of files: the diff shows those. -->

## How it was tested

<!-- Which kinds of tests are new (unit, integration, end to end, a manual check) and what each proves, and which existing tests changed and why. Only what you actually ran. No command transcripts or logs: CI shows those. -->

## Change fragment

<!-- The fragment's path, e.g. changes/add-sync-retry.md. Or write "Not product-changing:" and the reason, e.g. "Not product-changing: docs only." -->

## Security considerations

<!-- If this touches sync, the relay, auth, storage or the on-disk format: what could go wrong for a user's data or keys, and why it does not. Otherwise write "Not applicable." -->
<!-- State only what this change means for users' data and keys. A weakness you found and did not fix never goes here, in a commit or in a code comment: report it privately as SECURITY.md describes. -->

Follow-up: <!-- The GitHub handle of the person who understands this change and answers review on it, with its @. Required. -->
