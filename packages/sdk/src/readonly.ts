// Why a rich-text binding is read-only for a member whose role writes
// (RFC 0013, "A member of another account"; Carsten, 2026-11-28, NOC-608,
// NOC-625).

/**
 * Why a binding is read-only although the member's role writes:
 * `richTextOtherAccount`, a member of another account than the space's
 * creating account, whose rich-text writes the SDK refuses until a
 * dependency update (RFC 0013, "A member of another account").
 */
export type ReadOnlyReason = "richTextOtherAccount";
