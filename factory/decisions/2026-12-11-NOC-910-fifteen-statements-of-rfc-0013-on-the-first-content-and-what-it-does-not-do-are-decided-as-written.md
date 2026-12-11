# 2026-12-11 · NOC-910 · Fifteen statements of RFC 0013 on the first content and on what it does not do that no decision stated are decided as written

- Decided by: Carsten, 2026-12-11, on NOC-910 (option 1, "Option 1", https://linear.app/nocentraldb/issue/NOC-910#comment-5e3fa1f3), after the ticket held all 15 statements with the recommendation "decide all 15 as written"
- Why: the design review of #718 (NOC-903), which gave the sections "The first content" and "What this does not do" full sidecar lines as NOC-712 requires, found statements in older RFC text that rest on no decision, or only in part. Each describes how the shipped code behaves, or a limit that follows from decisions already made. They are decided as RFC 0013 states them:
  1. "The first content": "`nc.richText.fromMarkdown(markdown)` writes a whole document, and only into an empty field: on `create`, or on a field that holds no content in the copy", emptiness judged on the writer's copy;
  2. a waiting edit: "Shred, erasure and removing the device do not reach it; clearing the site's data does";
  3. "**An app that leaves out the binding's measures**, or converts the document with a ProseMirror schema of its own, deletes what that schema does not know";
  4. "the guard catches it in the binding, not in an app's own code";
  5. "**An older `ncdb model build` drops the vocabulary.**";
  6. "The current `ncdb model check` and the check on the device refuse that lock as a removal, so nothing is folded differently, but the app does not open its database until the lock is built again with the current `ncdb`";
  7. "**No embeds but images**, and no comments or suggestions.";
  8. "and deleted text stays in the log";
  9. a parked rich-text write by a member of another account: "it folds once the rule is lifted";
  10. "**No protection against a writer.** A member that may write can delete a whole document, as it can clear any field; the deletion is a change in the log, and an app can bring the text back from history";
  11. "The outbox keeps what a hide event lets it write";
  12. "When `localStorage` is full, the edit is kept only as far as the browser lets the worker finish";
  13. "An attribute the rendering does not show, on a node it knows, is kept but not shown";
  14. "an update written in the old space after a move is not carried over by the SDK";
  15. "**No Yjs 14.** Rule 1 is Yjs 13's integration".
- Instead of: deciding them one by one, each with what the owner wants instead (option 2).
- Topics: rfc-0013, rich-text
