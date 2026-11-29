//! Sets the compiler cfg `ncdb_rich_text` in every build of the crate, a
//! build from crates.io included, so that every build holds rich text
//! (Carsten, 2026-11-29, NOC-628, A; NOC-640). A build script, not a
//! feature: no app turns rich text off or on through Cargo, as the npm
//! package always holds it too.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(ncdb_rich_text)");
    println!("cargo::rustc-cfg=ncdb_rich_text");
}
