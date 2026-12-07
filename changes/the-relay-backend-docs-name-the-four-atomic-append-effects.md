---
type: internal
tickets: [NOC-832]
components: [relay]
---
The relay backend's `append` documentation, in RFC 0007 and on `RelayStore`, names the four effects an append applies atomically; deleting a shredded key's record follows the accepted shred and is not one of them.
