---
type: security
tickets: [NOC-978]
components: [sdk-rust, sdk-ts]
---
## Description
`members.add` refuses an invitation whose certificate carries no account key statement when a statement the device holds names the certificate's account key and a newer statement it holds for the same account replaced that key. The refusal is `invalidCertificate`, as for a certificate whose own statement a newer one replaced.

## Advisory
pending
