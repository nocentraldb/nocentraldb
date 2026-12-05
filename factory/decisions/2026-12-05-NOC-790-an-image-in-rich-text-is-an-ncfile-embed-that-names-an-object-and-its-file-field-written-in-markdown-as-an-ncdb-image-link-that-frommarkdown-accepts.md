# 2026-12-05 · NOC-790 · An image in rich text is an ncFile embed that names an object and its file field, written in Markdown as an ncdb image link that fromMarkdown accepts

- Decided by: Carsten, 2026-12-05, NOC-790 (option 1, comment 859616e3)
- Why: The file's key, erasure and deletion stay with the file field, and the document only points to it, as a mention points to a person; the embed holds an alt text and no key. fromMarkdown accepts the form ![alt](ncdb:<space id>/<object id>/<field>) and still refuses every other image.
- Instead of: A node that carries the file's reference, key included, in the Yjs document, its Markdown and its history.
- Topics: rfc-0022, files, rich-text, rfc-0013
