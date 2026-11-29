// The type of a core that runs outside the page, natively, for `nc.open`'s
// `core` option (RFC 0020; NOC-669, Q2). What it starts stays internal to
// the SDK (nativeStart.ts), so the bridge's `Core` and `connect` never
// become public names (NOC-669, Q1).

declare const native: unique symbol;

/** A core that runs outside the page, natively, as `tauri()` from `@nocentraldb/sdk/tauri` gives it for `nc.open({ ..., core })` (RFC 0020). The app passes it on as it is. */
export interface NativeCore {
  readonly [native]: true;
}
