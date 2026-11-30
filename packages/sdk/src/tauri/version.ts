// The SDK's version, which the page's `open` sends the Tauri plugin: the
// plugin refuses a page of another release (RFC 0020, "The packages";
// NOC-669, Q4). The package's build writes the version of package.json
// here (build.mjs); the sources hold a placeholder no release has.

/** The version of `@nocentraldb/sdk` this page runs. */
export const VERSION: string = "0.0.0-source";
