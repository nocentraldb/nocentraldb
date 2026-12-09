# 2026-12-07 · NOC-826, NOC-695 · Fourteen statements of RFC 0013 on anchored edits and on what changes for developers that no decision stated are decided as written

- Decided by: Carsten, 2026-12-07, on NOC-826 (option 1, "Option 1", https://linear.app/nocentraldb/issue/NOC-826#comment-65938d53)
- Why: the design review of #671 found statements in RFC 0013's "An agent: anchored edits" and "What changes for developers" that rest on no decision, most of them describing what is built since NOC-436. They are decided as RFC 0013 states them, point 12 as pm's reading worded it, as built:
  1. "An edit names the version and one or more quotes with their replacements";
  2. "the edits of one call go into one change and apply in order";
  3. the core "parses the replacement with the same vocabulary";
  4. it "writes the smallest change, text by characters, marks by ranges, blocks by type, under the agent's leased client id";
  5. "An edit whose quote spans several blocks may also add, remove or reorder whole blocks within the quote.";
  6. "`{ append: markdown }` adds them at the end of the document";
  7. "A person who types inside the quoted sentence while the agent works keeps every keystroke, and the agent's edit still applies";
  8. "a block's type changes only when the replacement changes it, since that rewrites the block";
  9. changing a block's type "rewrites the block in Yjs, so a person's concurrent typing in it is `lost`";
  10. next to a node in the middle of a run of text, "the agent quotes the text on one side of the node whole: up to the block's start or end, or to the nearest mention, hard break or tag";
  11. "A quote copied from the Markdown is found; one written from memory may not be";
  12. an anchored edit's errors "name the edit's index and the number of matches", not the field, as the core builds them;
  13. "a rich-text field reads as Markdown in `space.get` and queries";
  14. "`space.inspect` lists a rich-text field's lost operations, and `$conflicts` names the field while it has any".
- Instead of: deciding them except named points, each named point getting its own ticket (option 2); for point 12, changing the core so that its errors name the field.
- Topics: rfc-0013, rich-text, agents, errors
