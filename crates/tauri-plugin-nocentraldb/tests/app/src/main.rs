//! A minimal Tauri app whose page runs the SDK through `core: tauri()`
//! (crates/tauri-plugin-nocentraldb/tests/app/page/page.ts). The page
//! reports each step to this side, which prints it and ends the process
//! with the outcome; run.mjs reads the lines.

use std::time::Duration;

use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

/// One line of the page's report.
#[tauri::command]
fn report(line: String) {
    println!("E2E {line}");
}

/// The page is done: the process ends with its outcome.
#[tauri::command]
fn finish(app: AppHandle, ok: bool) {
    println!("E2E finished {}", if ok { "ok" } else { "FAILED" });
    app.exit(if ok { 0 } else { 1 });
}

/// Opens the window `label` at the page with `query`.
#[tauri::command]
async fn open_window(app: AppHandle, label: String, query: String) -> Result<(), String> {
    WebviewWindowBuilder::new(&app, label, WebviewUrl::App(format!("index.html?{query}").into()))
        .build()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn main() {
    let dir = std::env::var("NCDB_E2E_DIR").expect("NCDB_E2E_DIR names the databases' directory");
    let limit = std::env::var("NCDB_E2E_SECONDS")
        .ok()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or(120);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(limit));
        println!("E2E finished timeout");
        std::process::exit(2);
    });
    tauri::Builder::default()
        .plugin(tauri_plugin_nocentraldb::Builder::new().dir(dir).build())
        .invoke_handler(tauri::generate_handler![report, finish, open_window])
        .run(tauri::generate_context!())
        .expect("the app runs");
}
