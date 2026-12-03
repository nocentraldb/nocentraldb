// Creates target/ in the current directory, with the CACHEDIR.TAG cargo
// writes into a target directory it creates itself, and keeps an existing
// one as it is. The task repo:target-dir runs it before any cargo task
// (NOC-781): cargo creates a missing target/ by renaming a temporary
// directory onto it, and that rename can replace the empty target/ another
// cargo has just created as the parent of its own CARGO_TARGET_DIR, such as
// target/rich-text, which then fails. Once target/ exists, cargo leaves it.
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const TARGET = "target";
const TAG = `Signature: 8a477f597d28d172789f06886806bc55
# This file is a cache directory tag created by cargo.
# For information about cache directory tags see https://bford.info/cachedir/
`;

mkdirSync(TARGET, { recursive: true });
const tag = join(TARGET, "CACHEDIR.TAG");
if (!existsSync(tag)) writeFileSync(tag, TAG);
