// The lock the benchmark opens with: the Rust SDK's test model with a
// rich-text `body` on tasks, whose vocabulary holds the paragraph and the
// bold mark the simulated typist writes (src/typing.rs), as
// scripts/sdk-browser/richText.e2e.test.mjs adds its own.
import { readFileSync } from "node:fs";
import { LOCK } from "../../sdk-browser/build.mjs";

export const lock = () => {
  const base = JSON.parse(readFileSync(LOCK, "utf8"));
  base.collections.tasks.fields.body = {
    rule: 1,
    since: 3,
    type: "ncdb/richText",
    vocabulary: { marks: ["bold"], nodes: ["paragraph"] },
  };
  return base;
};

/** The TypeScript model of the same fields, as nc.model takes it. */
export const MODEL = `nc.model({
  tasks: nc.collection({
    title: nc.string(),
    body: nc.richText({ vocabulary: { nodes: ["paragraph"], marks: ["bold"] } }),
  }),
})`;
