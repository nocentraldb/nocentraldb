---
type: fix
tickets: [NOC-1073]
introduced: 0.2.0
components: [sdk-ts]
---
## Symptom
In a browser, a tab with a rich-text editor open took the database over again and again while its page was hidden, a few hundred times in 10 s after a single call, which costs CPU and battery. An edit made there in code took over a hundred takeovers to be stored. An editor shown again did not show what another, visible tab had written meanwhile, and reported that the latest changes could not be loaded.

## When
An app in a browser with a rich-text binding (`space.richText`, `ncEditor`) open in a tab whose page is hidden, behind another tab or app, once the tab makes a call. The last case: another tab opened the database while the editor's page was hidden.

## Cause
A hidden page gives the database up, and each call it makes takes the database over in a new core. On each new core the binding opened its lease again, which is a call, so it took the database over again. A write needs its lease and then the write in one core, and the tab gave the database up between the two. A tab that opened the database while another was hidden said nothing to the hidden tab's binding, whose lease had gone with the core it gave up.

## Fix
A hidden tab that took the database over for its calls gives it up once a turn of the page passed with none of its own calls in flight, so a call made on the answer of the one before runs in the same core; after 2 s at the latest, and at once when another tab calls. While the page is hidden and nothing the binding wrote waits for an answer, it opens its lease again only before its next call, or once the page is shown. A binding learns that its lease is gone when its tab gives the database up, and opens it again then, so a binding shown again shows what other tabs and devices wrote meanwhile.
