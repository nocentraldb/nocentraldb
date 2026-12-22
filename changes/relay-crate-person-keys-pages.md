---
type: breaking
tickets: [NOC-1025]
components: [relay]
---
## Problem
The `ncdb-relay` crate could only read and answer every person-key record of a space at once, which does not fit into one message for a space of more than about a hundred persons.

## Use
`Relay::person_keys_page(reader, space, after)` answers one page, a `PersonKeys` with its `records` and the `next` id to ask again after; `wire::person_keys(req, space, &page.records, page.next)` encodes it. A decoded `Request::PersonKeys` carries the request's `after`.

## Migration
Code that matches `Request::PersonKeys { req, space }` adds `after` (or `..`). Code that calls `wire::person_keys(req, space, &records)` passes the page's `next`, or `None`. A backend that implements `RelayStore` adds `person_keys_after(space, after, limit)`, which returns at most `limit` of the space's records after `after`, in person-key id order.
