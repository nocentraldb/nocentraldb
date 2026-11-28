// nc.edge (RFC 0018, R1, "The form"; NOC-569): an edge collection is a
// collection with two ends, each an nc.ref field of its name, optional
// fields and options as nc.collection takes them, and one index per end,
// `by` and the end's name, each nc.index({ where: [end] }). `ncdb model
// build` reads it as a collection with the key `edge`, its ends in order.
// The build refuses an edge without exactly two ends, a field that takes an
// end's name, and an index that takes an end index's name.
import { describe, expect, expectTypeOf, test } from "vitest";
import { nc } from "../src/index.ts";

/** The key under which nc.model hides the description `ncdb model build` reads. */
const DESCRIBE = Symbol.for("nocentraldb.model.describe");

type Described = { collections: Record<string, unknown> };

const draft = (model: object): Described => {
  const describe = (model as Record<symbol, (() => Described) | undefined>)[
    DESCRIBE
  ];
  if (describe === undefined) throw new Error("not a model");
  return describe();
};

const nodes = {
  projects: nc.collection({ name: nc.string() }),
  areas: nc.collection({ name: nc.string() }),
  organizations: nc.collection({ name: nc.string() }),
  people: nc.collection({ name: nc.string() }),
};

describe("an edge collection describes a collection with its ends", () => {
  test("each end is an nc.ref field, with an index by the end's name, and edge names the ends in order", () => {
    const model = nc.model({
      ...nodes,
      projectAreas: nc.edge({ project: "projects", area: "areas" }),
    });
    expect(draft(model).collections.projectAreas).toEqual({
      edge: ["project", "area"],
      fields: {
        project: { type: "ncdb/ref", targets: ["projects"], rule: 1 },
        area: { type: "ncdb/ref", targets: ["areas"], rule: 1 },
      },
      computed: [],
      views: [],
      indexes: {
        byProject: {
          fields: [{ field: "project", direction: "asc" }],
          equal: 1,
        },
        byArea: { fields: [{ field: "area", direction: "asc" }], equal: 1 },
      },
    });
  });

  test("the end indexes are the ones nc.index({ where: [end] }) describes", () => {
    const byHand = nc.model({
      ...nodes,
      projectAreas: nc.collection(
        { project: nc.ref("projects"), area: nc.ref("areas") },
        {
          indexes: {
            byProject: nc.index({ where: ["project"] }),
            byArea: nc.index({ where: ["area"] }),
          },
        },
      ),
    });
    const edge = nc.model({
      ...nodes,
      projectAreas: nc.edge({ project: "projects", area: "areas" }),
    });
    const { edge: ends, ...rest } = draft(edge).collections.projectAreas as {
      edge: unknown;
    };
    expect(ends).toEqual(["project", "area"]);
    expect(rest).toEqual(draft(byHand).collections.projectAreas);
  });

  test("an end takes a list of collections, as nc.ref does", () => {
    const model = nc.model({
      ...nodes,
      filings: nc.edge({
        item: ["projects", "people"],
        area: "areas",
      }),
    });
    const filings = draft(model).collections.filings as {
      fields: { item: unknown };
    };
    expect(filings.fields.item).toEqual({
      type: "ncdb/ref",
      targets: ["projects", "people"],
      rule: 1,
    });
  });

  test("fields and options are nc.collection's: its own indexes join the end indexes", () => {
    const model = nc.model({
      ...nodes,
      projectOrganizations: nc.edge(
        { project: "projects", organization: "organizations" },
        { role: nc.oneOf(["for", "partner"]) },
        { indexes: { byRole: nc.index({ where: ["role"] }) } },
      ),
    });
    const described = draft(model).collections.projectOrganizations as {
      fields: Record<string, unknown>;
      indexes: Record<string, unknown>;
    };
    expect(Object.keys(described.fields)).toEqual([
      "project",
      "organization",
      "role",
    ]);
    expect(described.fields.role).toEqual({
      type: "ncdb/choice",
      options: ["for", "partner"],
      rule: 1,
    });
    expect(Object.keys(described.indexes)).toEqual([
      "byProject",
      "byOrganization",
      "byRole",
    ]);
  });

  test("an edge may be deprecated, as a collection may", () => {
    const model = nc.model({
      ...nodes,
      projectAreas: nc
        .edge({ project: "projects", area: "areas" })
        .deprecated("Use filings."),
    });
    expect(draft(model).collections.projectAreas).toMatchObject({
      deprecated: "Use filings.",
      edge: ["project", "area"],
    });
  });
});

describe("the build refuses", () => {
  const refusal = (edge: unknown) => () =>
    draft(nc.model({ ...nodes, projectAreas: edge as never }));

  test("an edge without exactly two ends", () => {
    expect(refusal(nc.edge({ project: "projects" } as never))).toThrow(
      "projectAreas: an edge takes exactly two ends; this one names 1.",
    );
    expect(
      refusal(
        nc.edge({
          project: "projects",
          area: "areas",
          person: "people",
        } as never),
      ),
    ).toThrow(
      "projectAreas: an edge takes exactly two ends; this one names 3.",
    );
  });

  test("a field that takes an end's name", () => {
    expect(
      refusal(
        nc.edge({ project: "projects", area: "areas" }, {
          area: nc.string(),
        } as never),
      ),
    ).toThrow(
      "projectAreas.area: the field takes the name of an end of the edge; name it otherwise.",
    );
  });

  test("an index that takes an end index's name", () => {
    expect(
      refusal(
        nc.edge(
          { project: "projects", area: "areas" },
          { note: nc.string() },
          { indexes: { byArea: nc.index({ where: ["note"] }) } },
        ),
      ),
    ).toThrow(
      "projectAreas.byArea: the index takes the name of the index of the end area, which the build adds; name it otherwise.",
    );
  });
});

describe("types", () => {
  const model = nc.model({
    ...nodes,
    projectOrganizations: nc.edge(
      { project: "projects", organization: "organizations" },
      { role: nc.oneOf(["for", "partner"]) },
      { indexes: { byRole: nc.index({ where: ["role"] }) } },
    ),
  });

  test("an edge reads its ends as references and its fields as declared", () => {
    type Edge = nc.Infer<typeof model.projectOrganizations>;
    expectTypeOf<Edge["project"]>().toEqualTypeOf<
      { space: string; id: string } | undefined
    >();
    expectTypeOf<Edge["role"]>().toEqualTypeOf<
      "for" | "partner" | nc.Unknown | undefined
    >();
  });

  test("the end indexes are queries that fix the end, beside the edge's own", () => {
    expectTypeOf(model.projectOrganizations.indexes.byOrganization.where)
      .parameter(0)
      .toEqualTypeOf<{ space: string; id: string } | null>();
    expectTypeOf(
      model.projectOrganizations.indexes.byRole.where,
    ).toBeFunction();
    expect(Object.keys(model.projectOrganizations.indexes)).toEqual([
      "byProject",
      "byOrganization",
      "byRole",
    ]);
  });
});
