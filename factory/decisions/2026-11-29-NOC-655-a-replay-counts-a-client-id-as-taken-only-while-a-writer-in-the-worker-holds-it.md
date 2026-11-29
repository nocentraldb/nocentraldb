# 2026-11-29 · NOC-655 · A replay of the outbox counts a client id as taken only while a binding or an agent's lease in the worker holds it, and frees it afterwards

- Decided by: coding agent (NOC-655)
- Why: a worker the browser ends with its page, the case the outbox exists for, never gives its leases back, so the table `rich_text_clients` keeps them marked as leased. Judged by that mark, every closed tab's entry would read as `clientIdTaken` and be dropped. In 0.1 one worker holds the database at a time, so the writers it knows, its open bindings and its agent's leases, are all the writers there are. `richText.replay` refuses as taken only when one of them holds the id, writes under the nonce the table keeps for it, and then marks it free with the clock reached.
- Instead of: trusting the table's mark, which drops what the outbox must keep; or clearing every mark when a worker opens the database, which RFC 0012's tabs, each with its own core, would make wrong.
- Topics: rich-text, rfc-0013, browser, tabs, client-ids
