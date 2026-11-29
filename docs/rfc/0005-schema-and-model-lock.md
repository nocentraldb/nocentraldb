# RFC 0005: The schema language and model.lock.json

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-11

This RFC defines how a developer describes the model of an app once, in TypeScript, and the versioned `model.lock.json` that `ncdb model build` produces from it. The Rust core, the TypeScript SDK and the Rust SDK all read `model.lock.json`; none of them reads the TypeScript.

It starts from the example in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page) and builds on the change, the keys and the merge rules of RFC 0002, RFC 0003 and RFC 0004; [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) links each.

**Status.** Decided, 2026-11-10.

**At 0.1.** Partly built. Built: the schema functions `nc.*`, `ncdb model build` and `ncdb model check`, the lock and its checks when a database opens, personal fields and references. Not built: rich text and streams, which the build refuses; computed fields and views, which keep their names only; plugin field types in the TypeScript schema; `space.inspect`, `$raw` and `$conflicts`; `$movedFrom`, with the move of RFC 0016; and `samePersonAs` in TypeScript. Days and points in time, `nc.date()` and `nc.timestamp()`, came after 0.1.

**How to give feedback.** Reply in this RFC's discussion, [RFC 0005: The schema language and model.lock.json](https://github.com/nocentraldb/nocentraldb/discussions/144), one topic per reply, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

## What this RFC does not cover

- **Computed fields and views.** This RFC names the places where they go in the schema and in `model.lock.json`, so their names are reserved, but it does not design them. A later RFC does. Indexes are declared here (see [Indexes](#indexes)); how a query uses them is RFC 0006's.
- **Rich text and streams.** The agent task board needs a rich-text body, so this RFC reserves the names `nc.richText` and `nc.stream`. Their field types belong to later RFCs: rich text to [RFC 0013](0013-rich-text.md), whose vocabulary this RFC's lock and additive-change rule hold ([Field types](#field-types)); streams to an RFC not yet written.
- **Writing a field type plugin.** This RFC says how a schema uses a plugin's field type and how `model.lock.json` references it. How a plugin is written and registered is [RFC 0011](0011-plugin-field-types.md)'s, under the contract of RFC 0004: it is Rust compiled into the core, never code loaded at run time (2026-11-12, NOC-232).
- **The crypto of personal fields.** This RFC says how the schema marks a field as personal and ties it to a person. RFC 0003 encrypts it.
- **Migrations.** A change that is not additive is refused (see [The additive-change rule](#the-additive-change-rule)). That includes moving a field to a new rule version of its type, which RFC 0004 allows only with a migration. Migrations are a later RFC.

## Terms

| Term          | Meaning in this RFC                                                                                                                           |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Schema        | The TypeScript module in which a developer describes the model, with the functions of `@nocentraldb/sdk`.                                     |
| Model         | What the schema describes: the collections, their fields and each field's type.                                                               |
| Lock          | The file `model.lock.json`, which `ncdb model build` writes from the schema and the previous lock. The core and both SDKs read only the lock. |
| Collection    | A named kind of object, such as `tasks`. Every object belongs to exactly one collection and one space.                                        |
| Field         | A named, typed value of an object, such as `title`. Each field has exactly one field type.                                                    |
| Field type    | How a field stores its value and merges concurrent changes (RFC 0004), identified by a type id and a rule version.                            |
| Model version | A whole number that `ncdb model build` raises by one each time the model changes.                                                             |
| Old client    | An app or agent whose lock has a lower model version than the lock that wrote some of the changes it receives.                                |

The [glossary](../glossary.md) calls the TypeScript module the app's model in code, and uses "schema" only in general. This RFC keeps the module (the schema) and what it describes (the model) apart, because the lock records the second and not the first.

## The schema in TypeScript

A developer writes the schema once, as a TypeScript module that exports a model. This is the schema of the agent task board (RFC 0001, [Example applications](0001-nocentraldb.md#example-applications)), at model version 2:

```ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  people: nc.collection({
    name: nc.string().personal({ person: "self" }),
    email: nc.string().personal({ person: "self" }),
  }),
  tasks: nc.collection(
    {
      title: nc.string().describe("One line; what has to be done."),
      body: nc.richText(),
      status: nc.oneOf(["open", "in_progress", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      archived: nc.boolean(),
      tags: nc.set(nc.string()),
      assignee: nc.link("people"),
      notesAboutAssignee: nc.string().personal({ person: "assignee" }),
      dependsOn: nc.links("tasks"),
    },
    {
      computed: {
        blocked: nc.reach("dependsOn", { status: ["open", "in_progress"] }),
      },
      views: {
        ready: nc.view("tasks", {
          where: { blocked: false },
          sort: ["priority"],
        }),
      },
      indexes: {
        byStatusPriority: nc.index({
          where: ["status"],
          orderBy: ["priority"],
        }),
        byPriorityDesc: nc.index({ orderBy: ["-priority"] }),
      },
    },
  ),
});

export type Task = nc.Infer<typeof model.tasks>;
```

The schema is functions under one namespace, `nc.*`, with chained modifiers, and the model is one exported value. It is what RFC 0001 shows, needs no compiler setting, and lets TypeScript infer the app's types from the model. The styles not taken:

| Rejected                                                       | Why                                                                                                                                                                                                               |
| -------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reuse a validation library's schema (Zod, Valibot)             | They describe the shape of a value, not how it merges, and their types do not map to field types. Wrapping them would still need every concept of this RFC, and tie the public API to another project's releases. |
| A schema language of our own, in its own file (as Prisma does) | A second language to learn, parse and tool. GENESIS.md says the schema is written in TypeScript, and a developer's editor already understands TypeScript.                                                         |
| Table builders in the style of Drizzle                         | They describe SQL columns and migrations. Our local view is SQLite, but the developer's model is objects with merging fields, and migrations are what the additive-change rule avoids.                            |
| Classes with decorators                                        | Decorators describe one object at a time and need a compiler setting; a model is easier to read, diff and infer types from as one value.                                                                          |

### Collections

`nc.model({ ... })` takes the collections, keyed by name. `nc.collection(fields, options)` takes the fields, keyed by name, and an optional second argument with the places for computed fields (`computed`), views (`views`) and indexes (`indexes`).

`nc.edge(ends, fields, options)` declares an edge collection, a relation between two objects ([RFC 0018, "`nc.edge`"](0018-model-api-for-placement.md#r1-ncedge)): `ends` names exactly two ends, each with a collection or a list of collections, and each end is an `nc.ref` field of its name, so either end may live in the edge's own space or in another; `fields` and `options` are `nc.collection`'s. The build adds one index per end, `by` and the end's name with a capital first letter, such as `byProject`, each `nc.index({ where: [end] })`. It refuses an edge without exactly two ends, a field with an end's name and an index with an end index's name. An edge collection is a collection in every other way, and its lock entry names its ends under `edge`. An edge's object id derives from its ends, so one pair holds one edge in a space ([RFC 0018, "Unique per pair"](0018-model-api-for-placement.md#unique-per-pair)).

The schema says nothing about spaces. Any object of any collection can live in any space. Which space an object goes into is decided when the app creates it, not in the model, because the same model serves many spaces (one per project, one per shared document).

### Names

Collection and field names are the names that changes carry forever: RFC 0002 names the collection and the field of every operation by these names, not by numbers. A name is therefore part of the stored data, not just of the code.

- A name matches `^[a-z][A-Za-z0-9]{0,62}$`: it starts with a lower-case letter and has at most 63 characters, ASCII letters and digits only.
- Two names in the same scope may not differ only in case (`title` and `Title`), because the local view is SQLite, whose column names ignore case.
- A collection's fields, computed fields, views and indexes share one scope: a computed field cannot have the name of a stored field.
- Names that start with `_` or `$` are reserved for the core, which the pattern above already excludes.

The core keeps two hidden fields under such names, which no schema declares. `$person` holds a person's id on the person's object ([Identifying the person](#identifying-the-person)). `$movedFrom` is set in the new space's change when an object is moved there from another space ([RFC 0016, "Formats"](0016-moving-an-object.md#formats)): a set whose argument 1 is `{1: old space id}`, merged as a basic value, as `$person` is. It lets a member of both spaces find the object's history in the old space, and tells the new space's members the old space's random id and nothing more. Leaving it out was not taken: the new space would learn nothing of where the object came from, but no member, the mover included, could find its history from the new space.

The TypeScript key is the stored name. There is no alias in v1, so the TypeScript name cannot differ from the stored name: v1 is simpler without it, and an alias is additive and can come later as an optional key of the lock, without a format change. Numeric field ids in the lock were not taken: changes name fields by name ([RFC 0002, "Operations: object, field and value"](0002-change-and-log-format.md#operations-object-field-and-value)), and numbers would need a registry that two branches could fill differently.

### Field types

Each function returns a field. The functions map to the field types of [RFC 0001, "Field types we ship"](0001-nocentraldb.md#field-types-we-ship) and to the merge rules of RFC 0004:

| Function                      | Field type in the lock | Merge rule (RFC 0004)                                                                                                                      | Read value                                                                                                                                                                        |
| ----------------------------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `nc.string()`                 | `ncdb/string`          | Basic value: the last writer wins, losing writes stay as conflicts                                                                         | A string, NFC-normalised by the SDK on write                                                                                                                                      |
| `nc.int()`                    | `ncdb/int`             | Basic value                                                                                                                                | A signed 64-bit integer                                                                                                                                                           |
| `nc.float()`                  | `ncdb/float`           | Basic value                                                                                                                                | An IEEE 754 binary64 number                                                                                                                                                       |
| `nc.boolean()`                | `ncdb/boolean`         | Basic value                                                                                                                                | `true` or `false`                                                                                                                                                                 |
| `nc.oneOf([...])`             | `ncdb/choice`          | Basic value                                                                                                                                | One of the listed options, or an unknown option kept as written                                                                                                                   |
| `nc.date()`                   | `ncdb/date`            | Basic value whose value is a calendar day ([RFC 0004, "Days and points in time"](0004-merge-rules-basic-types.md#days-and-points-in-time)) | A day, with no time and no time zone                                                                                                                                              |
| `nc.timestamp()`              | `ncdb/timestamp`       | Basic value whose value is a point in time to the millisecond, in UTC                                                                      | A point in time                                                                                                                                                                   |
| `nc.set(element)`             | `ncdb/set`             | Set: add wins, lost removals stay readable                                                                                                 | The elements, in the order of their canonical bytes                                                                                                                               |
| `nc.link("collection")`       | `ncdb/link`            | Basic value whose value is an object id                                                                                                    | The target, with its resolution status                                                                                                                                            |
| `nc.links("collection")`      | `ncdb/links`           | Set of object ids                                                                                                                          | The targets, each with its resolution status                                                                                                                                      |
| `nc.ref("collection")`        | `ncdb/ref`             | Basic value whose value is a space id and an object id ([RFC 0004, "References"](0004-merge-rules-basic-types.md#references))              | The target's space id and object id; into its own space, its status is a link's; into another space, its state, ok, not accessible or missing, comes from the member's own copies |
| `nc.richText({ vocabulary })` | `ncdb/richText`        | Rich text, a Yjs document ([RFC 0013](0013-rich-text.md))                                                                                  | Its Markdown                                                                                                                                                                      |
| `nc.stream()`                 | reserved               | Later RFC                                                                                                                                  | Later RFC                                                                                                                                                                         |

`nc.set` takes one of the basic value functions as its element, except `nc.date()` and `nc.timestamp()`: `nc.set(nc.string())`, `nc.set(nc.oneOf(["bug", "feature"]))`. A set of links is `nc.links`, not `nc.set(nc.link(...))`.

`nc.link` and `nc.links` take one collection name, or a list of them when a link may point into several collections: `nc.links(["tasks", "milestones"])`. A link always points into the object's own space (RFC 0004).

`nc.richText` takes the field's vocabulary: the names of the nodes and the marks its editor's schema holds, `nc.richText({ vocabulary: { nodes: ["paragraph", "heading"], marks: ["bold", "link"] } })`. The lock keeps it under the field's key `vocabulary`, each list sorted and without duplicates: `"vocabulary": { "marks": ["bold", "link"], "nodes": ["heading", "paragraph"] }`. `nc.richText()` without it declares an empty vocabulary and writes no `vocabulary` key. The vocabulary may only grow ([Accepted](#accepted), [Refused](#refused)); it is no part of the merge rule, and the editor binding, not the core, checks it ([RFC 0013, "The field in the schema and the lock"](0013-rich-text.md#the-field-in-the-schema-and-the-lock)).

A field type from a plugin is used the same way: the plugin's package exports a function that returns a field, and the schema calls it next to the built-in ones. In v1 a plugin field is Rust only: only the Rust SDK registers plugins, and the TypeScript SDK has none ([RFC 0011, "TypeScript"](0011-plugin-field-types.md#typescript); 2026-11-20, NOC-362).

```ts
import { counter } from "@acme/ncdb-counter";

export const model = nc.model({
  tasks: nc.collection({
    votes: counter(), // Rust only in v1
  }),
});
```

### References into another space

Rights come from many small spaces (GENESIS.md), so related data often lives in different spaces, where a link cannot reach. An app keeps its customers in one space and their orders in another, so that a member who handles orders does not read the customers. A reference, `nc.ref`, names an object that may live in another space:

```ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  customers: nc.collection({
    name: nc.string().personal({ person: "self" }),
  }),
  orders: nc.collection(
    {
      customer: nc.ref("customers"),
      total: nc.float(),
    },
    { indexes: { byCustomer: nc.index({ where: ["customer"] }) } },
  ),
});
```

`nc.ref` takes one collection name, or a list of them, as `nc.link` does: `nc.ref(["customers", "leads"])`. It stores the target's space id and object id, and merges as a basic value: the last writer wins ([RFC 0004, "References"](0004-merge-rules-basic-types.md#references)). A reference reads like a link in the schema and in the lock, and the one thing a developer has to learn is that the target may live in another space. One collection only was not taken, because a field that may point to a customer or a lead would need two fields; nor was `nc.ref()` to any object, with no collection, because the SDK could neither type the target nor check its collection. Adding a collection to `targets` is accepted and removing one is refused, as for links ([The additive-change rule](#the-additive-change-rule)). The lock writes it as a link, with its own type id:

```json
{
  "customer": {
    "rule": 1,
    "since": 1,
    "targets": ["customers"],
    "type": "ncdb/ref"
  }
}
```

`byCustomer` finds all orders of one customer in one equality lookup (see [Indexes](#indexes)). The index holds one column per reference, the space id followed by the object id, 32 bytes compared by their bytes, as stored and whatever its state; an unset reference, and a value that does not fit, index as unset ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)). So the index is the same on every member of the space. Two columns, the space id and the object id, were not taken, because one field would become two columns, which no other type does; nor was the object id only, because an object id is unique only in its space, so a hostile member could make an order match a customer of another space.

`nc.ref` is the one function for a reference to one object, wherever the target lives ([RFC 0018, "One function, two cases"](0018-model-api-for-placement.md#one-function-two-cases)). A reference field takes `{ space, id }`, an object the SDK read, of which it takes `$space` and `$id`, or a bare object id, which names the written object's own space ([RFC 0009, "Field operations per field type"](0009-sdk-api.md#field-operations-per-field-type)). The value is stored as `[space id, object id]` in every case.

On read, the SDK resolves a reference into the space of the object that holds it as a link, from that space's copy alone: ok, deleted, missing, wrong collection or moved, the same on every member of the space ([RFC 0004, "How a reference resolves"](0004-merge-rules-basic-types.md#how-a-reference-resolves)). It resolves a reference into another space from the member's own copies to one of three states: ok, not accessible (the member is not in the target's space) or missing (not arrived, or deleted). That state differs from member to member, so no shared state depends on it (principle 2): computed fields and views never follow a reference into another space, an index on the reference holds its value and not its state, and the read object does not carry it ([Types for the app](#types-for-the-app)). An index through the reference depends on the state, and is member-local information ([Indexes](#indexes); [RFC 0018, R2](0018-model-api-for-placement.md#r2-an-index-through-a-reference-with-fields-of-the-referenced-object)). `space.inspect` gives the state per reference as `status`: a link's statuses for an in-space reference, `"ok"`, `"notAccessible"` or `"missing"` for a cross-space one, next to the reference's conflicts, and `$conflicts` names the field for its conflicts only, never for its state ([RFC 0009, "Conflicts, lost removals and link states"](0009-sdk-api.md#conflicts-lost-removals-and-link-states)). So a read object stays a function of its own space, and the state appears where a link's status already does. A read object that carries the state was not taken: two members with the same copy of the space would read different objects, and a view could not hold them. Nor does the SDK read the target along with the reference: every read of an order then reads a second space, and the read object would depend on two spaces.

A subscription re-runs when the referencing object changes, not when the target arrives, changes or is deleted, and not when the member joins or leaves the target's space: RFC 0006's notifications carry the objects a fold touched, in the space it folded, and the app already holds the target's id to subscribe to it. An app that shows the target reads it, and subscribes to it, in the target's space. A subscription on an index through the reference is the one exception: the fold of a change to the target fills the values the index reads beside each referencing object, and counts that object as touched, so the query re-runs when the target changes in its own space ([RFC 0018, "Subscriptions"](0018-model-api-for-placement.md#how-the-view-keeps-it)).

A reference gives no access to the target's space, and keeps no referential integrity. [RFC 0004, "What this does not do"](0004-merge-rules-basic-types.md#what-this-does-not-do) states its limits.

A reference takes `.describe(` and `.deprecated(`. It cannot be `.personal(`. A reference that is the `person` of a personal field is locked as a link: a personal field is sealed under its person's key in its own space ([RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key)), and a person who lives in another space has no key there that a shred could destroy. `ncdb model build` locks a new `nc.ref` that a personal field of its collection names as `person` as `ncdb/link`, with its targets, and the SDK refuses a target in another space for it with `invalidValue`, naming the field. So no core resolves a person through a reference, and a hostile member cannot name a person in another space: a link value cannot. A field already locked as `ncdb/ref` keeps its type, so the build refuses it as a `person` ([RFC 0018, "One function, two cases"](0018-model-api-for-placement.md#one-function-two-cases)).

A field locked as `ncdb/link` keeps its type when the schema writes `nc.ref` for it: the build keeps `ncdb/link` with its targets, rule version and `since`, so the lock and the model hash do not change, and `nc.link` and `nc.links` stay valid as they are. The SDK reads such a field as `{ space, id }` with the object's own space, resolves it as an in-space reference, which is how a link resolves, and refuses a write of a target in another space to it with `invalidValue`, naming the field: a link value cannot hold a space. An app that wants such a field to reach across spaces adds a new `nc.ref` field and deprecates the old one ([Modifiers](#modifiers)). The read shape changes for the app's code, from an id to `{ space, id }`, which the type checker shows; nothing changes for another member or for stored data ([RFC 0018, "Existing link fields read as references"](0018-model-api-for-placement.md#existing-link-fields-read-as-references)). There is no field of many references in v1: `nc.set` takes basic values only, and there is no `nc.refs`. `nc.refs("collection")`, a set of references, was not taken: it would be a second type, and a field with many values cannot be indexed in v1. Many references can come later as a field type of their own, without changing `ncdb/ref`.

### Days and points in time

Two field types hold dates, and they answer two different questions (2026-11-21, NOC-412). `nc.date()` holds a calendar day, such as a birthday or the day a task was done: it has no time and no time zone, and is the same day wherever it is read. `nc.timestamp()` holds a point in time, such as when an event occurred: an instant to the millisecond, in UTC. Both merge as basic values, the last writer wins ([RFC 0004, "Days and points in time"](0004-merge-rules-basic-types.md#days-and-points-in-time)):

```ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  people: nc.collection({
    name: nc.string().personal({ person: "self" }),
    birthday: nc.date().personal({ person: "self" }),
    diedOn: nc.date().personal({ person: "self" }),
  }),
  events: nc.collection(
    {
      title: nc.string(),
      occurredAt: nc.timestamp(),
      doneOn: nc.date(),
    },
    { indexes: { byOccurredAt: nc.index({ orderBy: ["-occurredAt"] }) } },
  ),
});
```

The lock writes each as a basic value, with its own type id:

```json
{
  "birthday": {
    "personal": { "person": "self" },
    "rule": 1,
    "since": 1,
    "type": "ncdb/date"
  }
}
```

**How the SDKs give them to the app.**

|                             | Day, `nc.date()`                                                                                                        | Point in time, `nc.timestamp()`                                                                                                                                                        |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| TypeScript, read and write  | A `string` `"YYYY-MM-DD"`, such as `"2026-11-21"`                                                                       | A JavaScript `Date`                                                                                                                                                                    |
| Rust, read and write        | `Date`, with `Date::new(2026, 11, 21)`, `year()`, `month()`, `day()`, and `"2026-11-21"` as its `Display` and `FromStr` | `Timestamp`, with `Timestamp::from_millis(1795288124636)`, `as_millis()`, `TryFrom` conversions from and to `std::time::SystemTime`, and `"2026-11-21T19:08:44.636Z"` as its `Display` |
| Written with                | `{ birthday: "1990-04-02" }`, and in Rust `Value::from(date)`                                                           | `{ occurredAt: new Date() }`, and in Rust `Value::from(timestamp)`                                                                                                                     |
| Refused with `invalidValue` | A text that is not `YYYY-MM-DD`, a day that does not exist (`"2026-02-30"`), a year outside 1 to 9999, or a `Date`      | An invalid `Date` (`new Date("x")`), one outside the years 1 to 9999, or a `string` or `number`                                                                                        |

- **A day in TypeScript is a `string`.** The text sorts, compares with `===`, survives `JSON.stringify` unchanged and reads as what it is. A JavaScript `Date` was not taken for a day: a `Date` is a point in time, and which day it falls on depends on a time zone the SDK cannot know, so a birthday written at midnight in Berlin would read as the day before in New York. `Temporal.PlainDate`, the type JavaScript's Temporal adds for exactly this, was not taken for v1: the SDK would need it in every engine it supports, or ship a polyfill. A field function typed `Temporal.PlainDate` can come later, with the same field type `ncdb/date`, as a `bigint` variant of `nc.int` can.
- **A point in time in TypeScript is a `Date`.** It holds exactly a millisecond in UTC, which is the field's value, and every library that formats dates takes it. The read gives a new `Date` each time, so an app that changes it changes nothing stored. A `number` of milliseconds was not taken: `nc.Infer` could not tell it from an `nc.int`, and an app would write seconds where milliseconds are meant without an error. An ISO text was not taken: an app could write `"2026-11-21T20:08:44+01:00"`, and the SDK would have to choose what that means.
- **The Rust SDK has two types of its own,** `Date` and `Timestamp`, as it has `Reference`, read with `get::<Date>` and `get::<Timestamp>`. A `SystemTime` converts to a `Timestamp` by rounding down to the millisecond, toward the past, so the TypeScript and the Rust SDK store the same value for the same instant. The types of `chrono`, `time` or `jiff` were not taken for the public API: the SDK's API would then follow another crate's major versions, and apps use different ones. Conversions to them can come later, behind features.

**Time zones.** A point in time is one absolute moment. It is stored in UTC, with no zone, and every reader shows the same moment in its own zone: a moment entered at 12:00 in London shows as 13:00 in Berlin, in winter and in summer alike, with `toLocaleString` or `Intl.DateTimeFormat`. The SDKs never apply a zone; showing a moment in the reader's zone is the app's job. A day is never converted: a birthday on 21 November stays the 21st in every zone, which is why it is a type of its own. Which day "today" is, or which moment "9:00 in Berlin" is, depends on a zone the app chooses, so the app works it out before it writes. A future appointment fixed to a local wall-clock time, such as "every Monday at 9:00 in Berlin", needs the zone's name as well, which the app stores in a field of its own: the moment alone would move the appointment when the zone's rules change, for example when a country changes its summer time. A time zone stored with each point in time was not taken ([RFC 0004, "Days and points in time"](0004-merge-rules-basic-types.md#days-and-points-in-time)).

**Indexes.** Both can be indexed. The view stores each as an SQLite `INTEGER`, the day count or the milliseconds, so an index sorts them as numbers, which is chronological order, the same on every member and every target ([RFC 0006, "The order of values"](0006-local-view.md#the-order-of-values)). An unset field and a value that does not fit sort as unset, first in ascending order.

**Dates kept as text.** A field that holds dates as text, such as `nc.string()` with `"2026-11-21"`, stays a text field: moving it to `nc.date()` changes its type, which [the additive-change rule](#the-additive-change-rule) refuses, because old clients would merge and read its values by another rule. The app adds a new `nc.date()` field, writes each value into it, and deprecates the text field. Old clients keep and forward the new field's changes and fold them after they upgrade, as for every new field ([Data from a newer model](#data-from-a-newer-model)).

`nc.date()` and `nc.timestamp()` take `.personal(`, `.describe(` and `.deprecated(`, as every basic value does: a birthday is personal data and can be erased like a name. They cannot be the element of `nc.set` in v1. A set orders its elements by their canonical bytes ([RFC 0004, "Sets"](0004-merge-rules-basic-types.md#sets)), where every positive integer comes before every negative one, so a set of days before and after 1970 would read out of order. A set of days can come later as a new field function, without changing `ncdb/date`.

### No required fields and no defaults

Every field may be unset. A field nobody has written reads as unset (`undefined` in TypeScript), whatever its type. There is no `required` and no default value in v1.

The reason is the additive-change rule. An object written by an old client never has the fields a newer model added, so a newer client must be able to read "unset" for every field anyway. A default value would also have to be the same on every client forever, or two clients would read different values from the same changes, and a required field cannot be enforced on data from other members. Defaults, recorded in the lock and never changed once set, and required fields that the SDK enforces on write, were not taken: they would pretend that "unset" does not exist.

### Modifiers

A field can carry three modifiers, chained after the field function:

- `.personal({ person })` marks the field as personal and ties it to a person (see [Personal fields](#personal-fields)).
- `.describe(text)` adds a description. It is copied into the lock, where an agent reading the model finds it. It changes nothing else.
- `.deprecated(reason)` hides the field from the SDK's TypeScript types and from writes, but keeps it in the model and in the data forever (see [The additive-change rule](#the-additive-change-rule)). It cannot be undone. There is no version after which no client will write the field again, because an old client can return after any time, so removing a deprecated field from the lock after a number of versions was not taken. It chains on `nc.collection(...)` too, and deprecates the whole collection the same way: the lock gives the collection `deprecated` and `deprecatedReason`, and the SDK hides the collection from its types and refuses writes into it with `deprecated`. One name for one idea: a developer who knows `.deprecated()` on a field finds it on a collection. An option in `nc.collection`'s second argument, `{ deprecated: "reason" }`, which spells the same thing a second way, was not taken; nor were collections that cannot be deprecated in v1, where the collection would stay in every type and new objects could keep appearing in it.

### Computed fields and views: named, not designed

The second argument of `nc.collection` has two places, `computed` and `views`, as in RFC 0001. `nc.reach` and `nc.view` are the names RFC 0001 introduced for one computed function and for a view. This RFC records only the names of computed fields and views in the lock, so that they take a name in the collection's scope. Their arguments and their entries in the lock are left to the computed-fields RFC.

### Indexes

GENESIS.md's principle 6 says queries run only through declared indexes. The schema declares them in the `indexes` place of `nc.collection`, by name:

- `nc.index({ where, orderBy })` names the fields a query fixes with equality, `where`, and the fields that order the result, `orderBy`, each in index order ([RFC 0018, "Named equality and order in an index"](0018-model-api-for-placement.md#r3-named-equality-and-order-in-an-index)). An `orderBy` name sorts ascending; a name with a leading `-` sorts descending. `byStatusPriority` above names `status` in `where`: a query on it names one status and pages through that status's tasks by priority. Either list may be left out, but not both, and no field is named twice.
- `nc.index(fields, options)` is a second spelling of the same index, and stays valid. It takes the fields in index order, each a field name, which sorts ascending, or `{ field, direction }` with `direction` `"asc"` or `"desc"`; its option `equal` is the number of leading fields a query must fix with equality, 0 by default. `nc.index({ where: ["status"], orderBy: ["priority"] })` and `nc.index(["status", "priority"], { equal: 1 })` build the same lock entry, byte for byte: the lock writes the `where` fields first, each ascending, then the `orderBy` fields with their directions, and `equal` is the number of `where` fields.
- The option `scope: "space"` puts the space id before the index's fields, so that a query on it runs in one space, through `space.find` ([RFC 0009, "Queries and indexes"](0009-sdk-api.md#queries-and-indexes)). Without it, an index spans every space of the member. Where the space id goes among the index's columns is RFC 0006's.
- An index can use basic values (`nc.string`, `nc.int`, `nc.float`, `nc.boolean`, `nc.oneOf`, `nc.date`, `nc.timestamp`), single links (`nc.link`) and references (`nc.ref`). A reference indexes as one column, the target's space id followed by its object id, as stored and whatever its state, so the index is the same on every member of the space ([RFC 0006, "Declared indexes"](0006-local-view.md#declared-indexes)). Sets, many links, rich text, streams and plugin types cannot be indexed in v1: a field with many values, or with no order of its own, needs its own rule for which rows it puts in an index. Computed fields in indexes belong to the computed-fields RFC.
- A personal field can be indexed. The view holds it in plaintext on the device anyway, and erases it from the view and its indexes after a shred (RFC 0006).
- An index may name a field of the object a reference names, a through field, written `reference.field`, in `where` and in `orderBy`: `nc.index({ where: ["area", "project.state"], orderBy: ["-project.priority"] })` ([RFC 0018, R2](0018-model-api-for-placement.md#r2-an-index-through-a-reference-with-fields-of-the-referenced-object)). The reference is an `nc.ref` field of the collection, an edge's end or any other. The field is declared, with one field type that an index takes, in every collection the reference names, and it takes one step only: `project.area.name` is refused. A query fixes a through field with a value of the target's field type, and each item of a page carries the targets under `$targets`. Such an index holds only the rows whose every reference it reads through resolves to ok, with the targets' values as this member's copies hold them, so it is member-local information, as a reference's state is: two members of one space can page the same query and find different rows.

Everything else about an index is [RFC 0006, "Declared indexes and ordered pages"](0006-local-view.md#declared-indexes-and-ordered-pages): every index ends with the space id and the object id so its order is total, how values compare (text by its UTF-8 bytes, unset first in ascending order), the one query shape, the check that every query uses its index, and keyset cursors.

An index is local: it is built from the view on each device and never travels in a change. Adding, changing or removing an index therefore affects only the app that ships the lock, never another member (see [Accepted](#accepted)).

### Types for the app

`nc.Infer<typeof model.tasks>` is the TypeScript type of a task as the app reads it: every field optional; a choice as the union of its options and `nc.Unknown`, `{ unknown: rawValue }`, for an option the lock does not list yet; a day as a `string` `"YYYY-MM-DD"` and a point in time as a `Date` ([Days and points in time](#days-and-points-in-time)); a link as an object id; and a reference as `{ space, id }`, the target's space id and object id, in the form `$space` and `$id` carry them ([RFC 0009, "Get by id"](0009-sdk-api.md#get-by-id)). It types an `nc.int` field as a `number`: a write must be a safe integer, between −(2^53 − 1) and 2^53 − 1, or the SDK refuses it with `invalidValue`. A stored value beyond that range, which another member or the Rust SDK can write, reads `undefined` and is named in `$raw`, and `space.inspect` returns it exactly, as a `bigint`. A set of ints that holds such an element reads the same way, as a whole. Ints in apps are priorities, counts, sizes and positions, far below 2^53, while a JavaScript `number` holds integers exactly only up to 2^53 − 1; values beyond the range show up in `$raw`, never silently rounded (principle 4). `bigint` was not taken: exact, but every read and write would use `3n`, `JSON.stringify` throws on it, and mixing it with a `number` throws. Nor was `number | bigint`, where every use of every int field has to handle both types. A variant typed `bigint` can come later as a new field function, with the same field type `ncdb/int`. How reads expose conflicts, lost removals, a link's status and a reference's state is [RFC 0009's](0009-sdk-api.md#conflicts-lost-removals-and-link-states): `space.inspect` gives a reference's state as `status`, `"ok"`, `"notAccessible"` or `"missing"`.

## The structure of model.lock.json

`ncdb model build` reads the schema and the previous `model.lock.json`, checks that the new model is an additive successor of the previous one, and writes the new lock. The lock is committed to the app's repository next to the schema, and ships with the app.

```sh
ncdb model build            # reads ./model.ts, writes ./model.lock.json
ncdb model build --model src/model.ts --lock src/model.lock.json
ncdb model check            # in CI: fails if the lock is out of date or the change is not additive
```

The lock is JSON, in one canonical form, so a reviewer reads the change to the model in the pull request, and every runtime parses it the same way. The forms not taken:

| Rejected                                                                   | Why                                                                                                                                                                                                      |
| -------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The SDKs read the TypeScript, or code generated from it, instead of a lock | The Rust core cannot read TypeScript, and generated code has no history. The lock is a small, versioned contract that every runtime reads the same way. Typed code can be generated from the lock later. |
| A lock without history, only the current model                             | The build could not tell an added field from a renamed one, so it could not refuse a non-additive change. `since` and deprecated entries are the history the check needs.                                |
| YAML or CBOR for the lock                                                  | YAML parses differently in different libraries; CBOR, like the changes, is not readable in a pull request. JSON is read the same everywhere and reviewed like code.                                      |

### An example

This is the lock of the task board above, at model version 2. Version 1 had only `tasks` with `title`, `body`, `status`, `priority` and `dependsOn`, the computed field, the view and the index `byStatusPriority`. The rich-text body is left out of the example, because its entry belongs to the rich-text RFC.

```json
{
  "collections": {
    "people": {
      "fields": {
        "email": {
          "personal": { "person": "self" },
          "rule": 1,
          "since": 2,
          "type": "ncdb/string"
        },
        "name": {
          "personal": { "person": "self" },
          "rule": 1,
          "since": 2,
          "type": "ncdb/string"
        }
      },
      "since": 2
    },
    "tasks": {
      "computed": {
        "blocked": { "since": 1 }
      },
      "fields": {
        "archived": { "rule": 1, "since": 2, "type": "ncdb/boolean" },
        "assignee": {
          "rule": 1,
          "since": 2,
          "targets": ["people"],
          "type": "ncdb/link"
        },
        "dependsOn": {
          "rule": 1,
          "since": 1,
          "targets": ["tasks"],
          "type": "ncdb/links"
        },
        "estimate": { "rule": 1, "since": 2, "type": "ncdb/float" },
        "notesAboutAssignee": {
          "personal": { "person": "assignee" },
          "rule": 1,
          "since": 2,
          "type": "ncdb/string"
        },
        "priority": { "rule": 1, "since": 1, "type": "ncdb/int" },
        "status": {
          "options": ["open", "in_progress", "done"],
          "rule": 1,
          "since": 1,
          "type": "ncdb/choice"
        },
        "tags": {
          "of": { "type": "ncdb/string" },
          "rule": 1,
          "since": 2,
          "type": "ncdb/set"
        },
        "title": {
          "description": "One line; what has to be done.",
          "rule": 1,
          "since": 1,
          "type": "ncdb/string"
        }
      },
      "indexes": {
        "byPriorityDesc": {
          "equal": 0,
          "fields": [{ "direction": "desc", "field": "priority" }],
          "since": 2
        },
        "byStatusPriority": {
          "equal": 1,
          "fields": [
            { "direction": "asc", "field": "status" },
            { "direction": "asc", "field": "priority" }
          ],
          "since": 1
        }
      },
      "since": 1,
      "views": {
        "ready": { "since": 1 }
      }
    }
  },
  "format": 1,
  "model": {
    "hash": "sha256:a59fed6588bc432d392c671b9ce7816babffc1fd7208187e4f2dd2c952e0531d",
    "id": "6f1c0e2a9b7d4c3e8a5f0b1d2c3e4f5a",
    "version": 2
  },
  "plugins": {}
}
```

The hash in the example is computed from the example as shown, without the rich-text body.

### The keys

At the top:

| Key             | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `format`        | The version of the lock's own format. This RFC defines format 1. A reader that does not know the format refuses the lock, because the lock ships with the app and a mismatch is a build error, not data to keep. A later format is a superset of the previous one, and every SDK reads every earlier format. Within a format, a later lock may add an optional key that changes no merge rule, such as a rich-text field's `vocabulary`; a reader ignores a key it does not know, so an older core reads such a lock and folds it as a newer core does. |
| `model.id`      | 128 random bits in hex, drawn by the first `ncdb model build` of the app and never changed. It names the model's lineage, so the SDK can refuse a lock that is not a successor of the newest one it opened the database with (see [Two checks: at build and on the device](#two-checks-at-build-and-on-the-device)).                                                                                                                                                                                                                                    |
| `model.version` | The model version: 1 for the first build, one higher for each build that changes the model. A build that changes only descriptions keeps the version.                                                                                                                                                                                                                                                                                                                                                                                                   |
| `model.hash`    | `sha256:` and the SHA-256 hash of the canonical JSON (RFC 8785) of `format`, `plugins` and `collections`, with every `description` removed. It identifies the model's content: two locks with the same hash describe the same model. It is a fingerprint, not a security feature.                                                                                                                                                                                                                                                                       |
| `plugins`       | The plugins whose field types the model uses, by namespace (see [How a field type is referenced](#how-a-field-type-is-referenced)).                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `collections`   | The collections, by name.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |

The number is what a person and an error message can use ("needs model version 7"), the hash says whether two locks describe the same model, the lineage id catches a lock that was started over, and `since` lets an old client say which version it is missing. A content hash only was not taken, because no person can read which version is newer; nor were semantic versions: every accepted change is additive, so a model never has a breaking version, and a whole number that grows by one says all there is.

Per collection: `since` (the model version that added it), `fields`, `computed` and `views` (names only, each with its `since`), `indexes`, `deprecated` and `deprecatedReason` when the collection is deprecated, as for a field, and for an edge collection `edge`, its two end names in the order of `nc.edge`'s `ends`. Each end is a field of type `ncdb/ref`, or `ncdb/link` when it is the `person` of a personal field ([References into another space](#references-into-another-space)), with its index `by` and the end's name on that field alone, `equal` 1. A reader that does not know `edge` reads the collection as a collection with two references and folds it the same way.

Per index: `fields`, an array in index order of `{ "field", "direction" }`, where `field` is a field of the collection or a through field written as its path, such as `"project.state"`, and `direction` is always written out as `"asc"` or `"desc"`; `equal`, the number of leading fields a query fixes, always written out; `scope`, written as `"space"` for an index with `scope: "space"` and left out for an index that spans every space; and `since`. A field name never holds a dot, so a core that does not know through fields refuses a lock with one as an unknown field, instead of reading the index on a field of its own collection ([RFC 0018, "The form"](0018-model-api-for-placement.md#the-form-2)).

Per field:

| Key           | Meaning                                                                                                                   |
| ------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `type`        | The field type id, such as `ncdb/string` or `acme/counter`.                                                               |
| `rule`        | The version of the field type's merge rule (RFC 0004, "The plugin contract").                                             |
| `since`       | The model version that added the field.                                                                                   |
| `options`     | For `ncdb/choice`: the options, in the order the schema lists them.                                                       |
| `of`          | For `ncdb/set`: the element's type, with `options` when the element is a choice.                                          |
| `targets`     | For `ncdb/link`, `ncdb/links` and `ncdb/ref`: the collections a target may be in.                                         |
| `personal`    | For a personal field: `{ "person": "self" }` or `{ "person": "<link field>" }`.                                           |
| `description` | The text of `.describe()`.                                                                                                |
| `deprecated`  | The model version that deprecated the field, and `deprecatedReason`, the text of `.deprecated()`.                         |
| `config`      | For a plugin's field type: its options, as the plugin defines them.                                                       |
| `vocabulary`  | For `ncdb/richText`: `nodes` and `marks`, the names its editor's schema holds, each sorted; left out when both are empty. |

### Canonical form

`ncdb model build` writes the lock in one form only: keys sorted by their UTF-16 code units (as RFC 8785 sorts them), two spaces of indentation, LF line endings, a final newline, and short objects on one line as a formatter would put them. Two builds of the same schema on the same previous lock give the same bytes, so `ncdb model check` can compare bytes, and a pull request shows only what changed.

### How a field type is referenced

A field type is referenced by its **type id** and its **rule version**:

- **Built-in types** have ids in the namespace `ncdb/`, which is reserved: `ncdb/string`, `ncdb/int`, `ncdb/float`, `ncdb/boolean`, `ncdb/choice`, `ncdb/date`, `ncdb/timestamp`, `ncdb/set`, `ncdb/link`, `ncdb/links`, `ncdb/ref`. Rule version 1 is RFC 0004's rule for each.
- **Plugin types** have ids `<namespace>/<name>`, where the namespace is a key of `plugins`. The entry names the plugin's packages, so a developer knows which crate to register with the core ([RFC 0011, "Handing plugins to the core"](0011-plugin-field-types.md#handing-plugins-to-the-core)):

```json
{
  "plugins": {
    "acme": { "crate": "acme-ncdb-counter", "npm": "@acme/ncdb-counter" }
  }
}
```

A field then reads `{ "type": "acme/counter", "rule": 2, "since": 3 }`. The package version is not in the lock: the type id and the rule version are the contract (RFC 0004: a merge rule never changes under the same type id and rule version), and any package version that implements that rule will do.

A client must run the exact rule version the lock names. Because the build refuses to move an existing field to another rule version (see the next section), an app that opens with its own lock always has the rule for every built-in field in it, and for every plugin field whose plugin it registers. A field whose plugin it does not register is parked, never folded by a guess ([RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered)).

## The additive-change rule

GENESIS.md gives up "free schema changes (rename, retype, delete a field)" so that clients that stay offline for weeks keep working, with "a check that refuses a model old clients cannot read". This section is that check. `ncdb model build` compares the new model with the previous lock and accepts a change only when every client that runs the previous lock can still store, forward and keep all data written under the new one, and every client that runs the new lock can read all data written under the previous one.

### Accepted

| Change                                                   | Why old clients still work                                                                                                                                                                                                                                                                                            |
| -------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Add a collection                                         | Old clients park operations on it (RFC 0002) and fold them after an upgrade.                                                                                                                                                                                                                                          |
| Add a field to a collection                              | The same. Objects written before read the new field as unset.                                                                                                                                                                                                                                                         |
| Add a personal field                                     | As adding a field.                                                                                                                                                                                                                                                                                                    |
| Append an option to a choice, or to a set of choices     | Old clients keep the new option as written and read it as an unknown option (RFC 0004).                                                                                                                                                                                                                               |
| Add a node or a mark to a rich-text field's `vocabulary` | The vocabulary is no part of the merge rule, so every client folds the field as before. An older app's editor meets the new name as a node it does not know, and the binding's three measures keep it editing ([RFC 0013, "An editor that cannot show a node"](0013-rich-text.md#an-editor-that-cannot-show-a-node)). |
| Add a collection to a link's or a reference's `targets`  | Old clients keep the link and read its status as **wrong collection** (RFC 0004), and keep the reference and read its state as **missing** ([RFC 0004, "References"](0004-merge-rules-basic-types.md#references)), until they upgrade.                                                                                |
| Add a computed field or a view (name only, for now)      | Computed values are derived locally; they are not in the changes.                                                                                                                                                                                                                                                     |
| Add, change or remove an index, or change its scope      | Indexes are built locally from the view (RFC 0006) and never travel in a change. A page cursor names its index and the model hash (RFC 0006), so a cursor from before the change is refused, not misread.                                                                                                             |
| Add, change or remove a description                      | Descriptions change no data. The model version stays.                                                                                                                                                                                                                                                                 |
| Deprecate a field or a collection                        | It stays in the lock and in the data. The SDK stops offering it to the app.                                                                                                                                                                                                                                           |
| Use a new plugin type for a new field                    | As adding a field.                                                                                                                                                                                                                                                                                                    |

Appending options and adding targets are accepted because a task board without a way to add a status is not usable for long, and old clients lose nothing. Only new collections, new fields and descriptions, with options and link targets fixed once added, was not taken. This relies on the reading of GENESIS.md in [Agreement with GENESIS.md](#agreement-with-genesismd).

### Refused

| Change                                                                                                               | Why it is refused                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Remove or rename a collection or a field                                                                             | Changes carry names. Data written under the old name would belong to nothing; an old client would keep writing the old name. Deprecate instead.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Change a field's type                                                                                                | Two clients would merge the same changes by different rules and diverge (principle 2).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| Move a field to a new rule version of its type                                                                       | RFC 0004 allows a new rule version only with a migration that every member runs before the schema uses it. Migrations are a later RFC; until it exists, the build refuses. A new field can use the new rule version at once, and the old field can be deprecated.                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Change a plugin field's `config`                                                                                     | A plugin type's `config` is part of its merge rule: two members that fold one field with different options could diverge (principle 2). A `config` that appears or disappears is a change too, since a field folded without options and the same field folded with them could merge differently; configs compare as JSON values, so another key order is no change (NOC-251; [decision](../../factory/decisions/2026-11-12-NOC-251-a-plugin-config-that-appears-or-disappears-is-a-change.md)). Add a new field with the new `config`, and deprecate the old one (2026-11-12, NOC-232; [RFC 0011, "A type that is not registered"](0011-plugin-field-types.md#a-type-that-is-not-registered)). |
| Remove, rename or reorder an option of a choice                                                                      | Stored values name options; order may become sort order in views.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Remove a node or a mark from a rich-text field's `vocabulary`                                                        | Content written with the name would hold a node or a mark the app no longer declares, and the binding would refuse the editor that still writes it. Keep the name.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Remove a collection from a link's or a reference's `targets`                                                         | Existing links would turn from **ok** to **wrong collection**, and references from **ok** to **missing**, on upgraded clients only.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Mark an existing field as personal                                                                                   | The field's earlier values are already in the log in plain form, under the space key only. Destroying a person key would not erase them, and a reader would believe it did (principle 4). Add a new personal field instead.                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Unmark a personal field, or change its `person`                                                                      | Old values stay sealed under person keys; new ones would not be. The field would be half erasable.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Turn a collection into an edge, an edge into a collection, or change an edge's ends or their order                   | An edge's object id derives from its ends in the order of `edge` ([RFC 0018, "Unique per pair"](0018-model-api-for-placement.md#unique-per-pair)); existing objects would no longer be found from their ends, and one pair could hold two edges. Add a new edge collection, and deprecate the old one.                                                                                                                                                                                                                                                                                                                                                                                         |
| Undeprecate a field                                                                                                  | Old clients that stopped writing it would not write it again. Add a new field instead.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| An index on a field that cannot be indexed, on an unknown field, or with an `equal` larger than its number of fields | The core could not build it, or no query could use it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| An edge whose two ends share a name, whose end is no reference field, or whose end lacks its index                   | The SDK could not derive the edge's id from its ends, or find an end's edges with one lookup.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| A collection or field name that breaks the naming rules, or collides in case with another name in its scope          | The local view could not store it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| A lock with another `model.id` or a lower `model.version` than the previous one                                      | It is not a successor of the previous model.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

A member that is offline for weeks cannot be shown to run a new rule version, so refusing to move an existing field to one keeps RFC 0004's rule without a large design v1 can avoid. Writing the migrations RFC before v1, and allowing it from the start, was not taken; nor was allowing it once a stated share of members runs the new version, without a migration, which diverges for every member it misses.

### An example of each

Version 2 above adds `people`, five fields of `tasks`, and keeps everything of version 1. `ncdb model build` accepts it:

```text
$ ncdb model build
model.lock.json: model version 1 -> 2
  + collection people (2 personal fields)
  + tasks.archived    ncdb/boolean
  + tasks.assignee    ncdb/link -> people
  + tasks.notesAboutAssignee ncdb/string, personal to tasks.assignee
  + tasks.estimate    ncdb/float
  + tasks.tags        ncdb/set of ncdb/string
  + index tasks.byPriorityDesc (priority desc)
additive: clients on model version 1 keep every change written under version 2.
```

A developer then changes `priority` from `nc.int()` to `nc.oneOf(["low", "high"])`, and renames `title` to `summary`. `ncdb model build` refuses and writes nothing:

```text
$ ncdb model build
model.lock.json: refused, the change is not additive (model version stays 2)
  x tasks.priority: type changes from ncdb/int to ncdb/choice.
    Clients would merge and read existing values differently.
    Add a new field instead, and deprecate tasks.priority.
  x tasks.title: removed. Changes name fields; data in tasks.title would belong to nothing.
    To stop using it, keep it in the schema with .deprecated("..."). To rename it, add tasks.summary.
```

### Two checks: at build and on the device

`ncdb model build` only knows the previous lock in the repository. If a developer deletes the lock, or two branches each build version 3 and the merge keeps one, the build cannot see what shipped before. So the same check runs a second time, on every device:

- The SDK stores, in the local database, the newest lock it has opened the database with ([RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) says where).
- When the app opens the database with a different lock, the SDK runs the additive check between the stored lock and the new one. It compares content, not just version numbers. A new lock that is an additive successor of the stored one opens the database and takes its place, in the same transaction that opens the view. If the new lock has another `model.id`, or is neither an additive successor of the stored one nor an older lock of which the stored one is a successor, the SDK refuses to open the database, with an error that names each refused change. It deletes and rewrites nothing.
- An app that is rolled back to an older version opens the database with an older lock. The SDK accepts that when the stored lock is an additive successor of the older one, and the app behaves as an old client: what it does not know stays in the database, as parked data. The older lock does not replace the stored lock. A later lock must still be an additive successor of the newest lock the device has opened, so a lock that forks from the older one, for example a branch that built its next version from it with a field of the same name and another type, is refused. Were it accepted, data written under the newer lock would be folded by other rules than the ones it was written by, and members would diverge (GENESIS.md, principle 2).

The check runs on the device because the build can be bypassed by deleting the lock or by a bad merge, and the device holds the data that would be at risk; trusting the build check alone was not taken. It runs against the newest lock, not the last one: if an older lock took the stored lock's place after a rollback, a lock that forks from the older one would pass the check against it and fold data written under the newer lock by other rules. Storing the last lock that opened the database was not taken for that reason, and keeping both the newest and the last lock, and checking against each, would be the most to build.

The limit: a device that has opened a newer lock once refuses every lock that does not descend from it, even after the app was rolled back on purpose. The developer then builds the next lock from the newer one, which removes nothing.

Two branches that both raise the version conflict in `model.lock.json`, so git makes the developer resolve it; `ncdb model build` on the merged schema then writes the next version. A lock that shipped from a branch and was then dropped is caught by the device check.

## Data from a newer model

Old clients exist: an agent on a laptop that has been closed for three weeks, a phone that has not updated its app. They receive changes written under a newer model. Principle 3 says they keep what they do not understand yet. This RFC adds no new mechanism for it; it relies on the format of RFC 0002 and the rules of RFC 0004, and says how they meet:

1. **Changes write fields, never whole objects.** Every operation names one field of one object (RFC 0002). An old client that edits a task writes only the fields it knows; it cannot overwrite or drop a field it does not know, because it never writes the object as a whole. This is why the schema needs no "unknown fields" bucket.
2. **An operation on an unknown collection or field is parked.** The old client stores the whole change in its log, forwards it, folds the operations it knows, and parks each operation on an unknown collection or field on its own, as [RFC 0002, "The atomic unit"](0002-change-and-log-format.md#the-atomic-unit) settles. After an upgrade the core folds what it parked in stamp order, as if it had just arrived. Each field's state is a function of the set of its operations (RFC 0004), so the upgraded client reaches the same state as a client that had the new model all along.
3. **An unknown option is kept as written.** A choice, or a set of choices, holding an option the old lock does not list keeps the raw value; the app reads it as an unknown option (RFC 0004).
4. **A link into an unknown target collection is kept.** Its status reads **wrong collection** on the old client, and **ok** after the upgrade, with no change to the link.
5. **Values outside the schema are kept, never repaired.** A value of the wrong kind (a string in an `ncdb/int` field, written by a buggy or hostile member) is kept as written, and the app reads the raw value, as RFC 0004 does for an option the reader's schema does not list. RFC 0004's contract (C5) requires that such a value causes no panic and that the state still converges; this RFC adds no read status for it. The SDK reads such a field as unset and names it in `$raw`, and `space.inspect` gives the raw value ([RFC 0009, "Get by id"](0009-sdk-api.md#get-by-id)). The SDK never writes such a value.
6. **Parked data is visible.** The SDK reports, per space, how many changes and operations are parked and why (unknown collection, unknown field, unknown type, another model), and the highest model version among the parked changes and operations of the app's own model. The writer's model version travels in the payload as a "may ignore" key for this: it costs a few bytes inside the ciphertext, the relay cannot see it, and old clients can ignore it. No model version in changes, with the SDK reporting only that changes are parked and why, was not taken. An app can show "Some data needs a newer version of this app" instead of hiding it. Changes parked as "another model" are counted apart, under their reason: their model version belongs to another lineage, and no upgrade of this app reaches it ([RFC 0002, "The writer's model"](0002-change-and-log-format.md#the-writers-model)).

The other direction is simpler. A newer client reading data written under an older model finds every field the older model did not have unset, which every field allows (see [No required fields and no defaults](#no-required-fields-and-no-defaults)).

What this does not do, stated plainly:

- An old client cannot read, query or index data in fields it does not know. Computed fields and views on an old client are computed from what it understands, so they can differ from an upgraded client's until it upgrades. This is RFC 0002's reading of principle 2 ([RFC 0002, "Versioning"](0002-change-and-log-format.md#versioning-old-clients-keep-what-they-do-not-understand)): every client that understands all the changes it holds reaches the same state.
- A client that never upgrades never reads the new fields. It still keeps and forwards them.
- Deprecated fields stay in every copy and in every sync. Deprecation saves the developer from the field, not the disk.
- A change names the model that wrote it, but that stops honest and buggy apps, not a hostile member. A space records the `model.id` it was created with in its genesis ([RFC 0008, "Genesis"](0008-membership.md#genesis)), and the SDK refuses to write into a space of another model. Every sealed change carries its writer's `model.id` and model version in payload key 64 ([RFC 0002, "The writer's model"](0002-change-and-log-format.md#the-writers-model)), and a member parks, whole, every change whose key 64 names a `model.id` other than the one of its own `model.lock.json`. In a space whose genesis names another `model.id` than the member's lock, every sealed change parks as "another model", whatever its key 64 says, as soon as its payload opens, so a change without key 64 does not fold there either; control changes of that space still fold, so the member knows the space's members and the relay's rules hold, and the parked changes stay in the log and are counted ([RFC 0009, "Open and close"](0009-sdk-api.md#open-and-close), "Spaces of another model"; NOC-57; [decision](../../factory/decisions/2026-11-11-NOC-57-a-space-of-another-model-parks-every-sealed-change.md)). So two apps with different `model.id`s that write into one space, with the same field name for fields of different types, cannot make members fold one field by two rules. The first guard stops honest apps at the first write; the second makes a buggy or hostile client's changes park the same way on every member instead of folding by the wrong rule. Two apps that should share a space then share one model lineage. The space's `model.id` only, the `model.id` in each change only, and allowing two models in one space, with a note in the docs to document the risk, were not taken. In a space of the member's own model, a change that carries no key 64, or the space's own `model.id`, is folded by the rules of the member's lock; its writer gains nothing new, since a member can already write any value into any field.

## Personal fields

[RFC 0001, "Field types we ship"](0001-nocentraldb.md#field-types-we-ship) says a basic value can be marked as personal when the field is added, and tied to a person. This RFC defines the marking only; RFC 0003 defines the person key and the encryption, and RFC 0002 the sealed value that carries the person-key id.

A field is personal when the schema chains `.personal({ person })` to it. `person` says which person the field is about:

- `"self"`: the object is the person. `people.email` is about the person the `people` object stands for.
- The name of a link field of the same collection, written `nc.link` or `nc.ref`, which the build then locks as a link ([References into another space](#references-into-another-space)): the field is about the person that link points to. `tasks.notesAboutAssignee` holds notes about whoever `tasks.assignee` names.

### About whom, not by whom

A personal field is sealed under the key of the person it is **about**, never under the key of its author. `tasks.notesAboutAssignee` holds what someone wrote about the assignee, for example "prefers calls in the morning"; erasing the assignee erases those notes. The assignee's own writing is something else: a task title or a comment the assignee wrote about other things is not about the assignee, is not sealed under their key, and is not erased with them. What stays of the assignee as author is their member id in the header of each change they wrote (RFC 0002), so the audit trail still shows that a change came from them, without anything they were said to be.

Two things are not erasure, stated plainly:

- **Removing a member is not erasure.** Removing a member blocks their access to the space from then on (RFC 0003, a new space key generation). Their member key, the data they wrote and the personal fields about them all stay. Only a shred destroys a person key.
- **Being a member is not needed to be a person.** Most persons in an app never log in. They have no account and no member key; the app only holds data about them.

### A person who is not a user

A CRM keeps customers who never use the app:

```ts
export const model = nc.model({
  customers: nc.collection({
    name: nc.string().personal({ person: "self" }),
    address: nc.string().personal({ person: "self" }),
    birthDate: nc
      .string()
      .personal({ person: "self" })
      .describe("ISO 8601 date, YYYY-MM-DD."),
    segment: nc.oneOf(["lead", "active", "former"]),
  }),
});
```

The customer has no account and no member key. `name`, `address` and `birthDate` are sealed under the customer's person key; `segment` is not personal and is not erased. When the customer asks, by email for example, to have their data erased, a user of the app starts the erasure as a work order ([GENESIS.md](../../factory/GENESIS.md), "Work orders"): one member performs the shred, and a second account signs it off, as [RFC 0003, "Account sign-off of a shred"](0003-keys-and-cryptography.md#account-sign-off-of-a-shred) requires. The API for starting and signing such a work order belongs to the work-order RFC and the SDK's API review, not to this RFC.

### Identifying the person

Within a space, the person is identified by the object id of the person's object. The SDK asks RFC 0003's person-key store for that person's key in the space and seals the value with it.

Across spaces this is not enough. Object ids belong to one space, so the same customer recorded in two spaces is two objects with two ids, while RFC 0003 shreds a person's key "in every space the account can reach". The core knows that the two objects are one person through a **person id**: 128 random bits, separate from object ids, that the core keeps on every object a personal field names as its person, and carries over when the app records the same person in another space, with `tx.create`'s option `samePersonAs` ([RFC 0009, "Personal fields"](0009-sdk-api.md#personal-fields)). Each member maps a person id to the person's person-key id in each space, so a shred reaches every space the member can map. [RFC 0003, "The person key"](0003-keys-and-cryptography.md#the-person-key) keeps the person id on members only, inside the encrypted payload; the relay sees only per-space person-key ids. So one erasure reaches every space without the app finding each copy, which is the promise to RFC 0001's team lead. Per space only was not taken: an erasure work order would list each person object, space by space, which puts the search back on the app. Nor was a person id derived from an external identifier, such as a hash of an email address: it is guessable and is itself personal data. The marking in the schema does not depend on the person id. The person need not be a member of the space; it is usually a customer, a patient or an employee the data is about.

**Where the person id is kept.** The core keeps it, with the person's person-key id in the space, in a hidden field of the person's object, `$person`, which every object a personal field names as its person carries (2026-11-12, NOC-244). It is written in the same change as the object's first personal value, as a set whose argument 1 is `{1: person id (16 random bytes), 2: person-key id (16 random bytes)}`, and merges as a basic value. Members read it, and the relay does not, since the payload is sealed under the space key. A write to a personal field reads `$person` on the object itself, for `"self"`, or on its person link's target, and seals the value under that person-key id. `samePersonAs` copies the person id and draws a new person-key id for the new space, since RFC 0003 keeps one key per person id per space. `$person` is never a schema's field: names that start with `$` are reserved for the core (see [Names](#names)). A person-key id derived from the person id and the space id was not taken: RFC 0003 draws it at random and never derives it from who the person is. Nor was keeping the person id only on the sealed values themselves: then nothing would name a person's key before their first value is written, and a link to a person with no personal value yet could not be sealed for.

### What the build checks

- `person` is `"self"`, or names a field of the same collection whose type in the lock is `ncdb/link`. A link field with several target collections is allowed. A new field written `nc.ref` that a personal field names is locked as `ncdb/link` first; a field locked as `ncdb/ref` is refused ([References into another space](#references-into-another-space)).
- The link field named as `person` is not itself personal: it holds an object id, which the relay cannot read anyway, and the SDK needs it to find the key.
- In v1, only basic values can be personal: `nc.string`, `nc.int`, `nc.float`, `nc.boolean` and `nc.oneOf`. Sets, links and references cannot. A set compares its elements by their bytes (RFC 0004), and a sealed value has different bytes each time it is written, so a set of sealed values could not tell two equal elements apart. A link must stay readable to resolve its target, and a reference points into another space, where its target's person has no key ([References into another space](#references-into-another-space)). Rich text and streams decide for themselves in their RFCs. The person as any field's value, such as an email address, instead of an object, was not taken: it ties the person key to a value that can change and is itself personal.
- A field is personal from the version that adds it, or never (see [Refused](#refused)).

The build cannot check that the person link is set when a personal field is written. The SDK refuses such a write with `noPerson`: sealing the value under no person would make it unerasable, and choosing a person would guess ([RFC 0009, "Personal fields"](0009-sdk-api.md#personal-fields)).

### Two limits

Stated plainly:

- **The person is chosen when the value is written.** If `tasks.assignee` changes from Alice to Bob, a `notesAboutAssignee` written before the change stays sealed under Alice's key, and one written after under Bob's. Concurrent writes may seal under different persons. This converges, because each sealed value names its person-key id (RFC 0002), but erasing Bob does not erase the note Alice's key sealed.
- **Only marked fields are erasable.** Personal data in a field the schema does not mark, a task's `title` for example, is not encrypted with a person key, and erasure does not reach it. RFC 0001 says the same of unmarked free text. The next section says what an app does about it.

### Personal data in free text

NoCentralDB does not and cannot find a person's name inside free text. A title, a comment or a rich-text body that says "call Anna Schmidt about the invoice" holds Anna's name in plain form under the space key, and erasing Anna does not reach it (principle 4). Detecting names in text would need a guess, and a guess that misses a name would let a reader believe an erasure reached what it did not.

Keeping names out of free text is therefore the app's job. A core that scans free text for names of known persons and seals them was not taken, for the reason above; nor was saying nothing beyond "erasure does not reach unmarked text", which leaves every app to find the risk on its own. An app whose free-text fields may name persons:

1. **Knows which fields those are:** comments, descriptions, bodies, anything a person or an agent types freely.
2. **Stores a reference to the person, not the name:** the person's object id, or their person id ([Identifying the person](#identifying-the-person)), written into the text as a mention token where the user typed the name.
3. **Resolves the reference when it displays the text,** from the person's personal fields: the mention shows the person's current `name`.

After a shred, the reference no longer resolves to a name: the person's personal fields are erased, so the mention shows a placeholder such as "erased person", and no name was ever stored in the text. This is the recommended pattern, not a feature of the core: the core neither inserts mention tokens nor checks that an app uses them. What a mention token looks like is an idea for the rich-text RFC and the SDK's API review, not a format this RFC defines.

What the pattern does not cover: a name a user types without making it a mention, text pasted from elsewhere, and exports and screenshots. Those stay as written.

## Where this differs from RFC 0001

The example in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page) is kept as far as it goes. `nc.model`, `nc.collection`, `nc.string`, `nc.oneOf`, `nc.int`, `nc.links`, `nc.reach`, `nc.view`, the `computed` and `views` places and `ncdb model build` keep their names and their meaning. Where this RFC differs:

1. **More field functions.** RFC 0001 shows four. This RFC adds `nc.float`, `nc.boolean`, `nc.set`, `nc.link`, `nc.ref` and the reserved `nc.richText` and `nc.stream`, because RFC 0004 defines floats, booleans, sets, single links and references into another space, and the agent task board needs a rich-text body. All are listed in [Public names](#public-names).
2. **Every field may be unset.** RFC 0001's `nc.int()` reads like a number that is always there. Under the additive-change rule it cannot be: a task written before `priority` existed has none. TypeScript types make every field optional.
3. **`priority: nc.int()` is last writer wins.** Two agents that raise a priority at the same time raise it once. RFC 0004 names the same limit; a counter is a different field type, possibly a plugin.
4. **`nc.view("tasks", ...)` inside `tasks` names its collection twice.** This RFC keeps RFC 0001's form as a placeholder and leaves the question to the computed-fields RFC: a view declared inside a collection may not need the collection's name, and a view across collections may belong at the model level.
5. **Personal fields: not any field.** RFC 0001 says any field can be marked as personal. This RFC allows it in v1 for basic values only, and only when the field is added, for the reasons in [Personal fields](#personal-fields).
6. **Indexes are declared.** RFC 0001 says queries run only through declared indexes, but its example declares none. This RFC adds the `indexes` place and `nc.index`.
7. **The schema module.** RFC 0001 does not say where the schema lives. This RFC has `ncdb model build` read `./model.ts` and its export `model` by default, and write `./model.lock.json` next to it.

## Agreement with GENESIS.md

- **"The schema is written once in TypeScript."** It is; the core and both SDKs read only the lock, which `ncdb model build` produces.
- **"Schema changes are additive; old clients keep data they do not understand yet."** The additive-change rule and [Data from a newer model](#data-from-a-newer-model).
- **"A check that refuses a model old clients cannot read."** The check runs twice: in `ncdb model build` and `ncdb model check`, and on every device when the app opens its database.
- **Principle 2, every copy converges.** The rule version of a field never changes without a migration, so every client merges every field the same way. Two models in one space would be a gap; the space's `model.id` and the writer's model in every change close it ([Data from a newer model](#data-from-a-newer-model)).
- **Principle 4, say plainly what it does not do.** The limits of parked data, of deprecation and of personal fields are stated where they arise.
- **Principle 5, a developer does not need to care about keys.** The schema marks a field personal and names its person; the developer never sees a key.

A reader could infer more than the design delivers, so the reading is stated: GENESIS.md's phrase "a model old clients cannot read" means here "a model whose data old clients cannot keep". Old clients do not read added fields, unknown options or new link targets; they keep them, report them as parked, and read them after an upgrade. The accepted changes in [Accepted](#accepted) rely on this reading.

## Public names

Every public name this RFC introduces or keeps, in one place. They are the first thing a developer types, so they are decided here, and the SDK and `ncdb` are built against them; the names of reads (conflicts, lost removals, link states) are [RFC 0009](0009-sdk-api.md)'s. "RFC 0001" means the name comes from RFC 0001's example; "new" means this RFC introduces it; "reserved" means the name is taken now and designed later.

**Schema functions** (from `@nocentraldb/sdk`, under the namespace `nc`):

| Name                | What it is                                                                                                                                                                                        | Origin             |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------ |
| `nc`                | The namespace export of `@nocentraldb/sdk` that holds the schema functions                                                                                                                        | RFC 0001           |
| `nc.model`          | Declares the model: the collections by name                                                                                                                                                       | RFC 0001           |
| `nc.collection`     | Declares a collection: its fields, and the places `computed` and `views`                                                                                                                          | RFC 0001           |
| `nc.edge`           | Declares an edge collection: two ends, fields and options as `nc.collection` takes them                                                                                                           | RFC 0018           |
| `nc.string`         | A string, basic value                                                                                                                                                                             | RFC 0001           |
| `nc.int`            | A signed 64-bit integer, basic value                                                                                                                                                              | RFC 0001           |
| `nc.float`          | A binary64 number, basic value                                                                                                                                                                    | new                |
| `nc.boolean`        | A boolean, basic value                                                                                                                                                                            | new                |
| `nc.oneOf`          | A choice from a fixed list of options, basic value                                                                                                                                                | RFC 0001           |
| `nc.date`           | A calendar day, basic value                                                                                                                                                                       | new                |
| `nc.timestamp`      | A point in time to the millisecond, in UTC, basic value                                                                                                                                           | new                |
| `nc.set`            | A set of basic values                                                                                                                                                                             | new                |
| `nc.link`           | A link to one object                                                                                                                                                                              | new                |
| `nc.links`          | Links to many objects                                                                                                                                                                             | RFC 0001           |
| `nc.ref`            | A reference to one object, which may live in another space                                                                                                                                        | new                |
| `nc.richText`       | Rich text, with the option `vocabulary` (`nodes`, `marks`)                                                                                                                                        | RFC 0013           |
| `nc.stream`         | A stream                                                                                                                                                                                          | reserved           |
| `nc.reach`          | A computed function                                                                                                                                                                               | RFC 0001, reserved |
| `nc.view`           | A view                                                                                                                                                                                            | RFC 0001, reserved |
| `nc.Infer`          | The TypeScript type of an object of a collection, as the app reads it                                                                                                                             | new                |
| `.personal(`        | Modifier: marks a field personal, with the option `person` (`"self"` or a link field's name)                                                                                                      | new                |
| `.describe(`        | Modifier: a description, copied into the lock                                                                                                                                                     | new                |
| `.deprecated(`      | Modifier: keeps a field or a collection in the model and the data, hides it from the app                                                                                                          | new                |
| `computed`, `views` | Two places in `nc.collection`'s second argument                                                                                                                                                   | RFC 0001           |
| `indexes`           | The place for indexes in `nc.collection`'s second argument                                                                                                                                        | new                |
| `nc.index`          | Declares an index: fields in order, with the options `equal` and `scope` (`"space"`, [RFC 0009](0009-sdk-api.md#queries-and-indexes)) and, per field, `field` and `direction` (`"asc"`, `"desc"`) | new                |

**CLI** (`ncdb`):

| Name                | What it does                                                                               | Origin   |
| ------------------- | ------------------------------------------------------------------------------------------ | -------- |
| `ncdb model build`  | Reads the schema and the previous lock, checks the change, writes `model.lock.json`        | RFC 0001 |
| `ncdb model check`  | The same check, writes nothing, fails if the lock is out of date or the change is refused  | new      |
| `--model`, `--lock` | The paths of the schema module and the lock; defaults `./model.ts` and `./model.lock.json` | new      |

**`model.lock.json`** (an on-disk format):

| Name                                                                                                                                                                                               | Origin   |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| The file name `model.lock.json`                                                                                                                                                                    | RFC 0001 |
| Top-level keys `format`, `model` (`id`, `version`, `hash`), `plugins`, `collections`                                                                                                               | new      |
| Collection keys `since`, `fields`, `computed`, `views`, `indexes`, `deprecated`, `deprecatedReason`                                                                                                | new      |
| Collection key `edge`                                                                                                                                                                              | RFC 0018 |
| Index keys `fields` (`field`, `direction`), `equal`, `scope`, `since`                                                                                                                              | new      |
| Field keys `type`, `rule`, `since`, `options`, `of`, `targets`, `personal` (`person`), `description`, `deprecated`, `deprecatedReason`, `config`                                                   | new      |
| Field key `vocabulary` (`nodes`, `marks`)                                                                                                                                                          | RFC 0013 |
| Plugin keys `npm`, `crate`                                                                                                                                                                         | new      |
| The type id namespace `ncdb/` and the ids `ncdb/string`, `ncdb/int`, `ncdb/float`, `ncdb/boolean`, `ncdb/choice`, `ncdb/date`, `ncdb/timestamp`, `ncdb/set`, `ncdb/link`, `ncdb/links`, `ncdb/ref` | new      |
| The type id `ncdb/richText`                                                                                                                                                                        | RFC 0013 |

## How this RFC is tested

`scripts/rfc-0005.test.mjs` and `scripts/rfc-0005-integrated.test.mjs`, run by `repo:test` in `pnpm gates`, check that this file links to RFC 0001's "The design in one page", that every link and its anchor resolve, links from other files included, that the sections it needs are present, that every `nc.*` function, modifier and `ncdb model` command used in an example is listed under [Public names](#public-names), that every JSON example parses, that the example lock is byte for byte the file `ncdb model build` writes (`crates/ncdb-core/tests/model_lock/rfc-0005-v2.lock.json`), that each rule of the design stands where it belongs, and that it reads as a fresh text whose choices each name why and the options not taken (`scripts/rfc-0005-fresh.test.mjs`). The design itself is tested where it is built: the Rust tests of `ncdb model build` and `ncdb model check` with a fixture for each accepted and each refused change.

## How this RFC relates to the others

It starts from the example in [RFC 0001, "The design in one page"](0001-nocentraldb.md#the-design-in-one-page), and follows the principles in [GENESIS.md](../../factory/GENESIS.md). It builds on [RFC 0002](0002-change-and-log-format.md) (the change and the log format), [RFC 0003](0003-keys-and-cryptography.md) (keys and cryptography) and [RFC 0004](0004-merge-rules-basic-types.md) (merge rules for basic values, sets and links). [RFC 0006](0006-local-view.md) (the local view) turns the collections, fields and indexes declared here into SQLite tables. Where this RFC differs from RFC 0001, it says so in [Where this differs from RFC 0001](#where-this-differs-from-rfc-0001).

## Decisions

- **2026-11-12 · A plugin field's `config` is part of its merge rule and cannot change.** ([decision](../../factory/decisions/2026-11-12-NOC-232-a-plugin-field-s-config-is-part-of-its-merge.md))
- **2026-11-12 · The core keeps the person id in the hidden field `$person`.** ([decision](../../factory/decisions/2026-11-12-NOC-244-personal-values-are-sealed-under-a-subkey-and-person-is-the-hidden-field.md))
- **2026-11-20 · A plugin field is Rust only in v1.** ([decision](../../factory/decisions/2026-11-20-NOC-362-plugin-field-types-are-rust-only-in-v1.md))
- **2026-11-21 · Two date types, a calendar day and a point in time to the millisecond in UTC, merge as basic values.** ([decision](../../factory/decisions/2026-11-21-NOC-412-a-calendar-day-and-a-millisecond-point-in-time-in-utc-are-two-basic-value-types.md))
- **2026-11-21 · A day is `nc.date()` and `ncdb/date`, a point in time `nc.timestamp()` and `ncdb/timestamp`, in Rust `Date` and `Timestamp`.** ([decision](../../factory/decisions/2026-11-21-NOC-412-day-and-point-in-time-are-nc-date-and-nc-timestamp.md))
- **2026-11-21 · TypeScript reads and writes a day as a `"YYYY-MM-DD"` string and a point in time as a `Date`.** ([decision](../../factory/decisions/2026-11-21-NOC-412-typescript-reads-a-day-as-a-string-and-a-point-in-time-as-a-date.md))
- **2026-11-21 · The Rust SDK has its own `Date` and `Timestamp` types, and a `SystemTime` rounds down to the millisecond.** ([decision](../../factory/decisions/2026-11-21-NOC-412-the-rust-sdk-has-its-own-date-and-timestamp-types.md))
- **2026-11-21 · Days and points in time are no set elements in v1.** ([decision](../../factory/decisions/2026-11-21-NOC-412-days-and-points-in-time-are-no-set-elements-in-v1.md))
- **2026-11-22 · Every sealed change of a space of another model parks as "another model", whatever its key 64 says.** ([decision](../../factory/decisions/2026-11-11-NOC-57-a-space-of-another-model-parks-every-sealed-change.md))
- **2026-11-22 · A plugin field's `config` that appears or disappears is a changed `config`.** ([decision](../../factory/decisions/2026-11-12-NOC-251-a-plugin-config-that-appears-or-disappears-is-a-change.md))
- **2026-11-22 · The hidden field `$movedFrom` names the space a moved object came from.** (NOC-447)
- **2026-11-27 · `nc.richText({ vocabulary })` declares a rich-text field's nodes and marks in the lock, which may only grow.** ([decision](../../factory/decisions/2026-11-27-NOC-553-a-rich-text-field-declares-its-vocabulary-in-the-schema-and-the-lock-which-may-only-grow.md))
- **2026-11-27 · `nc.ref` is the one function for a reference, and a reference into its own space resolves as a link does.** ([decision](../../factory/decisions/2026-11-27-NOC-552-nc-ref-is-the-one-function-for-a-reference-and-a-reference-into-its-own-space-resolves-as-a-link-does.md))
- **2026-11-27 · A reference that names the person of a personal field is locked as `ncdb/link`.** ([decision](../../factory/decisions/2026-11-27-NOC-552-a-reference-that-names-the-person-of-a-personal-field-is-locked-as-ncdb-link.md))
- **2026-11-27 · An edge collection is `nc.edge(ends, fields, options)`, as `nc.collection` takes fields and options.** ([decision](../../factory/decisions/2026-11-27-NOC-552-an-edge-collection-is-nc-edge-ends-fields-options-as-nc-collection-takes-fields-and-options.md))
- **2026-11-27 · An edge is unique per pair: its id is SHA-256 of `nocentraldb/edge`, the collection name and both ends, cut to 16 bytes.** ([decision](../../factory/decisions/2026-11-27-NOC-552-an-edge-is-unique-per-pair-its-id-is-sha-256-of-nocentraldb-edge-the-collection-name-and-both-ends-cut-to-16-bytes.md))

## History

- 2026-11-10 · First published (RFC 0001 to RFC 0010 rewritten as fresh texts, NOC-165)
- 2026-11-12 · RFC 0011, plugin field types, as the owner decided on NOC-232 (NOC-235, NOC-232, #231)
- 2026-11-12 · The RFCs record how a personal value is sealed and read (NOC-244, #248)
- 2026-11-19 · The RFC follows the glossary's terms, says under its status what 0.1 builds, and states no stale fact about the code (NOC-362, #387)
- 2026-11-19 · Decisions and History record the decisions and changes since the RFC's publication (NOC-362, #388)
- 2026-11-19 · A plugin is registered with the core, never loaded (NOC-362, #389)
- 2026-11-20 · Its dependencies moved to the end, content unchanged, at the owner's request (NOC-362, #387)
- 2026-11-20 · A plugin field is Rust only in v1, as the owner answered (NOC-362, #396)
- 2026-11-21 · Days and points in time: `nc.date()` and `nc.timestamp()`, as the owner answered (NOC-412, NOC-434, #430)
- 2026-11-22 · Every sealed change of a space of another model parks, and a plugin field's `config` that appears or disappears is refused as a change (NOC-379, NOC-57, NOC-251, #449)
- 2026-11-23 · Its status line and its Decisions entries name nobody who decided; the decision log records it (NOC-454, #449)
- 2026-11-23 · The hidden field `$movedFrom` of RFC 0016's move (NOC-474, #474)
- 2026-11-23 · Inline attributions keep the date and the ticket and name nobody who decided; the decision log records it (NOC-481, #475)
- 2026-11-27 · `nc.richText({ vocabulary })`, its lock key, and a vocabulary that may only grow (NOC-553, NOC-558, NOC-554, #509)
- 2026-11-27 · The named index form `nc.index({ where, orderBy })` beside `nc.index(fields, { equal })`, which builds the same lock entry (NOC-563, #516)
- 2026-11-27 · One reference type: an in-space reference resolves as a link, a reference that names a person is locked as a link, and `nc.ref` over a field locked as `ncdb/link` keeps it, as RFC 0018 decided (NOC-568)
- 2026-11-28 · `nc.edge(ends, fields, options)`, the collection key `edge`, the end indexes, and the refusal of a change to an edge's ends, as RFC 0018's `nc.edge` decided (NOC-569)
- 2026-11-29 · An index may name a through field, `reference.field`, which the lock writes as its path, as RFC 0018's R2 decided (NOC-570)
