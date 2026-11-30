# 2026-11-29 · NOC-588 · nc.richText.fromMarkdown refuses Markdown the core does not write, such as HTML or an image, with invalidValue

- Decided by: Carsten (2026-11-29, NOC-588, a)
- Why: a first document holds only what the core writes and reads back, so nothing an app passes is silently changed; accepting more later does not break an app.
- Instead of: keeping such Markdown as plain text, or writing it as tag nodes.
- Topics: rich-text, rfc-0013, sdk-api, errors
