// Why a rich-text binding is read-only for a member whose role writes
// (RFC 0013, "A member of another account"; Carsten, 2026-11-28, NOC-608,
// NOC-625), or after the core refused one of its writes (NOC-766). It is
// `string`, as `nc.Error`'s `code` is (Carsten, 2026-12-04, NOC-784).

/**
 * Why a binding is read-only although the member's role writes:
 * `richTextOtherAccount`, a member of another account than the space's
 * creating account, whose rich-text writes the SDK refuses until a
 * dependency update (RFC 0013, "A member of another account"); or the
 * code of a write the core refused, as `nc.Error` names it, such as
 * `notAllowed`, `notMember` or `tooLarge` (NOC-766).
 */
export type ReadOnlyReason = string;
