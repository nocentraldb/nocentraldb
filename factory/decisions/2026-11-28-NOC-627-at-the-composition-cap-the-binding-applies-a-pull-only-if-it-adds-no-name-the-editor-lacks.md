# 2026-11-28 · NOC-627 · At the 2 s cap of a composition, the binding applies a pulled change only if it adds no node or mark the editor lacks, and holds it until compositionend otherwise

- Decided by: Carsten, 2026-11-28, on NOC-627, through pm
- Why: the spike on NOC-555 showed that only a node the editor lacks ends a composition when the cap runs out, and in Chromium the composition's text then doubles (`xかかなy`); a change the editor can show leaves the composition intact, so it keeps arriving within 2 s. The check reads only the pulled update's items: 0.004 ms for a callout on a 100 KB document.
- Instead of: no cap while composing (B), ending the composition first (C), or a longer cap (D).
- Topics: rich-text, rfc-0013, sdk-ts, ime, unknown-nodes
