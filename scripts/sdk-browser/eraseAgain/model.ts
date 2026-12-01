// The model of the browser test that erases three people in one space
// (NOC-742, scripts/sdk-browser/eraseAgain.e2e.test.mjs), as the Vitest
// browser mode reproduction of the report declared it: a personal name
// about the person itself and a plain boolean, with the index over both
// that the report tried too. `ncdb model build` writes
// model.lock.json from it; `crates/ncdb/tests/fixtures.rs` checks that the
// lock is still what the build writes.
import { nc } from "../../../packages/sdk/src/index.ts";

export const model = nc.model({
  people: nc.collection(
    {
      name: nc.string().personal({ person: "self" }),
      archived: nc.boolean(),
    },
    { indexes: { byName: nc.index(["archived", "name"]) } },
  ),
});
