# 2026-12-14 · NOC-852 · A backend issues admissions of version 2 only to clients whose SDK reads them

- Decided by: pm, 2026-12-14, NOC-852, under the owner's decisions on admission version 2 (NOC-854, NOC-865)
- Why: an SDK from before admission version 2 refuses an `ncdb-admit-2:` text before anything reaches the relay, so its account could not create spaces. An app's backend therefore keeps issuing version 1, which sets no file limit, until every client in use carries an SDK that reads version 2; the order of an upgrade is the relay, then every client's SDK, then admissions of version 2.
- Instead of: issuing version 2 as soon as the relay reads it, which leaves older clients unable to create spaces.
- Topics: rfc-0015, admission, files
