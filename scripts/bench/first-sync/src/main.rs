//! The first-sync benchmark (NOC-632). `serve` fills a local relay with
//! rich-text changes and adds fresh devices; `reader` is one fresh native
//! device. run.mjs drives both, and the browser's device; see README.md.

mod args;
mod bridged;
mod memory;
mod reader;
mod serve;
mod typing;

fn main() {
    let mut given = std::env::args().skip(1);
    let mode = given.next().unwrap_or_default();
    let args = args::Args::parse(given);
    match mode.as_str() {
        "serve" => serve::run(&args),
        "reader" => reader::run(&args),
        _ => {
            eprintln!("usage: first-sync serve|reader --name value ... (see README.md)");
            std::process::exit(2);
        }
    }
}
