// The model of the Rust SDK's tests (NOC-88). `ncdb model build` writes
// model.lock.json from it; `crates/ncdb/tests/fixtures.rs` checks that the
// lock is still what the build writes. `open` runs in one space (RFC 0006,
// "Declared indexes"); `byPriority` and `byStatusPriority` span every space of the
// member. `projectAreas` is an edge collection (NOC-569).
import { nc } from "../../../../packages/sdk/src/index.ts";

export const model = nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
      project: nc.link("projects"),
      customer: nc.ref("projects"),
      doneOn: nc.date(),
      dueAt: nc.timestamp(),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
        byDueAt: nc.index([{ field: "dueAt", direction: "desc" }]),
      },
    },
  ),
  projects: nc.collection({ name: nc.string() }),
  areas: nc.collection({ name: nc.string() }),
  // An edge collection (RFC 0018, "`nc.edge`"): one edge per project and area.
  projectAreas: nc.edge(
    { project: "projects", area: "areas" },
    { note: nc.string() },
  ),
});
