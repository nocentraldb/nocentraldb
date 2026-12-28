// `nc.Error`, the one error class of the SDK (RFC 0009, "Errors"; Carsten,
// 2026-11-12, NOC-274): a string `code` that maps one to one to the Rust
// SDK's `ErrorCode`, the ids the error concerns as text, and, for
// `unknownAccount`, the account's fingerprint as a plain string of twelve
// blocks, and for a wrong typed pairing word its position and the tries
// left (Carsten, 2026-12-23, NOC-1039), and for `pairingExpired` why the
// request is no longer open (NOC-1035). An error never carries content, a
// key or a personal field (RFC 0003, "Keys never reach logs, errors or
// telemetry").

/** The one error class the SDK throws; match on `code`. */
export class NcError extends Error {
  /** RFC 0009's error code, such as `notFound` or `invalidValue`. */
  readonly code: string;
  /** The ids the error concerns, each as text. */
  readonly ids: readonly string[];
  /** For `unknownAccount`: the account's fingerprint, twelve blocks. */
  readonly fingerprint?: string;
  /** For the `invalidValue` of `accept` when a typed word does not match: the first word that does not match. */
  readonly position?: 1 | 2;
  /** Beside `position`: the pairs of words still allowed before the request is declined, 2 and then 1. */
  readonly triesLeft?: number;
  /** For every `pairingExpired`: why the pairing request or wait is no longer open. `"lapsed"`: it lapsed after 10 minutes, or this device does not know why it closed; start pairing again on the new device. `"withdrawn"`: the new device withdrew it. `"answered"`: a device of the account already answered, declined or challenged it; there is nothing to do on this device. `"notWaiting"`: the device scanned for `pairThroughRelay` waits for no answer from this account. `"replaced"`: the new device posted another request or a wait, which took this one's place; answer the newer request or scan the new device. */
  readonly reason?:
    | "lapsed"
    | "withdrawn"
    | "answered"
    | "notWaiting"
    | "replaced";

  constructor(
    code: string,
    message: string,
    ids: readonly string[] = [],
    fingerprint?: string,
    fields: {
      readonly position?: 1 | 2;
      readonly triesLeft?: number;
      readonly reason?:
        | "lapsed"
        | "withdrawn"
        | "answered"
        | "notWaiting"
        | "replaced";
    } = {},
  ) {
    super(message);
    this.name = "nc.Error";
    this.code = code;
    this.ids = [...ids];
    if (fingerprint !== undefined) this.fingerprint = fingerprint;
    if (fields.position !== undefined) this.position = fields.position;
    if (fields.triesLeft !== undefined) this.triesLeft = fields.triesLeft;
    if (fields.reason !== undefined) this.reason = fields.reason;
  }
}
