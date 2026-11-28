// The marker a core built with the compiler cfg `ncdb_rich_text` exports
// (NOC-461): crates/nocentraldb-wasm holds the rich-text bridge only with
// that cfg. The package's build (build.mjs) compiles its core with it and
// refuses a module that does not hold the marker, so the package never
// ships without rich text (NOC-606; Carsten, 2026-11-28, NOC-603). Not in
// the package: its `files` hold only dist/.

/** The marker, as the core's `RICH_TEXT` holds it. */
export const RICH_TEXT = "nocentraldb:rich-text";

/** Throws when `bytes`, the module at `path`, does not hold the marker: a core built without rich text, which the package must not ship. */
export const requireRichText = (bytes, path) => {
  if (!Buffer.from(bytes).includes(RICH_TEXT)) {
    throw new Error(
      `${path} holds no rich text, which the package ships: build the package's core with the cfg ncdb_rich_text`,
    );
  }
};
