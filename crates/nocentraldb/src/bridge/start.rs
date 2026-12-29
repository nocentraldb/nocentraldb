//! Where a core starts numbering what it gives the page (NOC-853,
//! NOC-1076).

/// Where a core starts numbering its handles, its cursors, its asks and
/// its later calls: at random below 2^48, so that a handle or a number of
/// one core, which a page kept across another tab's takeover, is unknown
/// to the next core and never names something there, and JavaScript holds
/// each number exactly.
pub(super) fn random_start() -> u64 {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("the platform's secure random generator failed");
    u64::from_le_bytes(bytes) % (1 << 48)
}
