---
type: feature
tickets: [NOC-853]
components: [sdk-ts]
---
## Problem

An editor on a rich-text field could not show a file, nor take one a person pasted or dropped into a note.

## Use

`NcFile` from `@nocentraldb/tiptap` embeds a file: an `ncFile` node that names an object and its file field. The app shows the file and decides where a new one lives:

```ts
import { NcFile, NcMention, ncEditor } from "@nocentraldb/tiptap";

NcFile.configure({
  render: async ({ space, id, field }) => preview(space, id, field), // an <img>, or a link for a file that is no image
  place: async (file) => {
    const original = await project.files.add(file, { name: file.name, type: file.type });
    const [id] = (await project.create(model.images, { original })).ids;
    return id === undefined ? undefined : { space: project.id, id, field: "original" };
  },
});
```

Until `render` answers, and when it gives nothing, the editor shows the embed's alt text, the file's name for a file a person pasted. The embed holds no file reference and no key. A field whose editor uses `NcFile` lists `ncFile` in its vocabulary.
