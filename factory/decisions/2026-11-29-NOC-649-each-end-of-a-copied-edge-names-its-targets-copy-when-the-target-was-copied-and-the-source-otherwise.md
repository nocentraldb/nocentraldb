# 2026-11-29 · NOC-649 · Each end of a copied edge names its target's copy when the target was copied, and the source otherwise

- Decided by: Carsten (2026-11-29, NOC-649, Q1 A, Q2 A)
- Why: Per end is what NOC-619 A proposes for references in general, and it keeps an end to a copied object inside the ad-hoc space; the copy's id still derives from the ends it names.
- Instead of: Naming both sources whenever not both ends were copied, or clearing the ends of an edge with one end copied.
- Topics: rfc-0018, edges, ad-hoc-spaces, ids

Q2 A: a reference that names a moved edge by its old id reads missing, since the trace under the old id leads to a space that holds the edge under its new id; RFC 0018's "What this does not do" says so. The move's `ids` give the edge's id in the new space. This covers edge ends only; NOC-619 stays open.
