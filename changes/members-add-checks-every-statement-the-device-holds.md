---
type: security
tickets: [NOC-977]
components: [sdk-rust, sdk-ts]
---
## Description
`members.add` refuses an invitation whose certificate a newer account key statement held anywhere on the device replaced: in any of its spaces, the account space included, or as its own account's statement. The refusal is `invalidCertificate`.

## Advisory
pending
