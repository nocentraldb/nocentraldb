// The model of the browser test that erases three people in one space
// (NOC-742, scripts/sdk-browser/eraseAgain.e2e.test.mjs), as the customer
// who reported it declared it: a personal name about the person itself, a
// plain boolean, and an index over both. `ncdb model build` writes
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
