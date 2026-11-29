---
type: fix
tickets: [NOC-647]
introduced: cycle
components: [core, sdk-ts]
---
## Symptom

In the browser, an open rich-text editor stopped working after its page had been hidden and shown again: it no longer showed what another device or tab wrote, though a read of the object did, and after one more typed character it turned read-only. What it wrote as the page went hidden could be lost. Closing and opening the editor again showed the text. With two browsers on one phone, every switch between them did this.

## When

When the page of an open `space.richText` binding is hidden and shown again, for example on switching apps or browsers on a phone, or tabs on a desktop.

## Cause

When its page is hidden, the tab that owns the database stops its worker and gives every rich-text lease back. When the page is shown again, a new worker opens the database, and the binding still named its lease by the old worker's handle, which the new worker does not know.

## Fix

An open binding opens its lease again when another worker takes the database over, asking for its own client id. It then pulls what it missed, and writes again, under the new lease, an edit the new worker refused meanwhile. Each call names the binding's client id beside its handle, so an old handle never reaches another binding. A pull that still fails is no longer silent: `body.status` reports `notFullyShown` with the reason until a pull succeeds. If another binding took the client id in the meantime, the binding writes on under a new one; an edit it made under the old id and had not yet written then fails as before, and the binding turns read-only.
