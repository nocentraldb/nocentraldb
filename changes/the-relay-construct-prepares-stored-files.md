---
type: feature
tickets: [NOC-852]
components: [relay]
---
## Problem
A relay deployed with the construct had nowhere to keep the spaces' stored files, and an operator could not limit their bytes.

## Use
The construct adds the table `ncdb-<stage>-files`, aborts uploads of stored files left unfinished for 7 days, and takes the optional setting `fileBytes`, the limit of stored bytes for an identity whose admission names none, which becomes `NCDB_FILE_BYTES`:

```ts
new Relay(stack, "Relay", {
  stage: "prod",
  settings: { relayId, allowedAccounts, fileBytes: 10 * 2 ** 30 },
  lambdaPackage,
});
```

The function presigns the URLs of a stored file's parts and of a committed file. The relay serves stored files on AWS from a later release; deploy this one first.
