//! NoCentralDB in a Tauri app (RFC 0020): the core runs natively in the
//! app's Rust process, on native SQLite and the platform keystore, and the
//! app's pages reach it through `@nocentraldb/sdk/tauri`.
//!
//! The app adds the plugin in its Rust `main`:
//!
//! ```ignore
//! tauri::Builder::default()
//!     .plugin(tauri_plugin_nocentraldb::init())
//!     .run(tauri::generate_context!())
//!     .expect("the app runs");
//! ```
//!
//! and a page opens its database with `nc.open({ ..., core: tauri() })`.
//! The plugin keeps the databases in `<app data>/nocentraldb/<name>/`;
//! [`Builder::dir`] keeps them elsewhere, and [`Builder::key_files`] keeps
//! their keys in files instead of the platform keystore, for an app's CI.
//! `nc.deleteDatabase({ name, core: tauri() })` deletes a closed database
//! with its keys (NOC-531). Every window shares one open
//! database per name, and each page that opens it has a session of its
//! own. The page's capability grants the permission `nocentraldb:default`,
//! and the plugin answers only the app's own pages.
//!
//! What the plugin does not do: it does not separate windows, so every
//! granted page reaches every space of the app; it does not protect
//! content from code in the app's process or a granted page; and an edit
//! typed in the last 500 ms is lost when the app crashes or is killed.

mod host;
mod origin;
#[cfg(test)]
mod tests;
mod texts;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nocentraldb::bridge::Databases;
use tauri::ipc::{Channel, InvokeBody, JavaScriptChannelId, Request, Response};
use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, RunEvent, Runtime, State, Webview, WindowEvent};

use host::{Host, Sink};

/// The plugin with its databases in `<app data>/nocentraldb/`, where
/// `<app data>` is Tauri's `app_data_dir()`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new().build()
}

/// The plugin with its settings: the directory that holds the databases.
#[derive(Debug, Default)]
pub struct Builder {
    dir: Option<PathBuf>,
    /// The directory of the databases' key files, when the keys are not
    /// kept in the platform keystore.
    key_files: Option<PathBuf>,
}

impl Builder {
    /// The plugin's settings, with the databases in `<app data>/nocentraldb/`.
    pub fn new() -> Builder {
        Builder::default()
    }

    /// Keeps the databases in `dir`, `dir/<name>/` each, instead of
    /// `<app data>/nocentraldb/`.
    pub fn dir(mut self, dir: impl Into<PathBuf>) -> Builder {
        self.dir = Some(dir.into());
        self
    }

    /// Keeps each database's keys in a file in `dir`, `dir/<name>.keys`,
    /// instead of the platform keystore: for an app's tests and CI, which
    /// then write no keychain entry. Only the files' permissions protect
    /// the keys, so an app ships without it.
    pub fn key_files(mut self, dir: impl Into<PathBuf>) -> Builder {
        self.key_files = Some(dir.into());
        self
    }

    /// The plugin, for `tauri::Builder::plugin`.
    pub fn build<R: Runtime>(self) -> TauriPlugin<R> {
        PluginBuilder::new("nocentraldb")
            .invoke_handler(tauri::generate_handler![open, call, delete_database])
            .setup(move |app, _api| {
                let dir = match self.dir {
                    Some(dir) => dir,
                    None => app.path().app_data_dir()?.join("nocentraldb"),
                };
                let databases = match self.key_files {
                    Some(keys) => Databases::new(dir).key_files(keys),
                    None => Databases::new(dir),
                };
                app.manage(Plugin {
                    host: Arc::new(Host::new(databases)),
                    released: Mutex::new(BTreeSet::new()),
                    quit_released: AtomicBool::new(false),
                });
                Ok(())
            })
            .on_page_load(|webview, payload| {
                // A reload or a navigation starts a new page in the webview:
                // the old page's sessions end, once what it sent on its way
                // out has arrived.
                if payload.event() == PageLoadEvent::Started {
                    let ending = webview.state::<Plugin>().host.ending(webview.label());
                    tauri::async_runtime::spawn(ending);
                }
            })
            .on_event(on_event)
            .build()
    }
}

/// The plugin's state in the app.
struct Plugin {
    host: Arc<Host>,
    /// The windows whose pages wrote what they held: their next close
    /// request goes through.
    released: Mutex<BTreeSet<String>>,
    /// The pages wrote what they held before the quit: the next exit
    /// request goes through.
    quit_released: AtomicBool,
}

impl Plugin {
    fn released(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.released
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A window's close and a quit wait until its pages wrote what their
/// rich-text bindings hold, for at most one second (RFC 0020, "Rich
/// text"). An app that handles the close itself, such as one that hides
/// its window, keeps doing so: the plugin asks again for the close it held.
fn on_event<R: Runtime>(app: &AppHandle<R>, event: &RunEvent) {
    let plugin = app.state::<Plugin>();
    match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } => {
            if plugin.released().remove(label) || !plugin.host.has_sessions(Some(label)) {
                return;
            }
            api.prevent_close();
            let written = plugin.host.closing(Some(label));
            let (app, label) = (app.clone(), label.clone());
            tauri::async_runtime::spawn(async move {
                written.await;
                app.state::<Plugin>().released().insert(label.clone());
                if let Some(window) = app.get_webview_window(&label) {
                    let _ = window.close();
                }
            });
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Destroyed,
            ..
        } => {
            plugin.released().remove(label);
            plugin.host.end_window(label);
        }
        RunEvent::ExitRequested { code, api, .. } => {
            if plugin.quit_released.swap(false, Ordering::Relaxed)
                || !plugin.host.has_sessions(None)
            {
                return;
            }
            api.prevent_exit();
            let written = plugin.host.closing(None);
            let (app, code) = (app.clone(), code.unwrap_or(0));
            tauri::async_runtime::spawn(async move {
                written.await;
                app.state::<Plugin>()
                    .quit_released
                    .store(true, Ordering::Relaxed);
                app.exit(code);
            });
        }
        _ => {}
    }
}

/// A header of `request` as text.
fn header<'a>(request: &'a Request<'_>, name: &str) -> Option<&'a str> {
    request.headers().get(name)?.to_str().ok()
}

/// A header of `request` as a number.
fn number(request: &Request<'_>, name: &str) -> Option<u64> {
    header(request, name)?.parse().ok()
}

/// The raw body of `request`.
fn raw(request: &Request<'_>) -> Result<Vec<u8>, String> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        InvokeBody::Json(_) => Err(texts::NOT_RAW.into()),
    }
}

/// `open`: the bridge's `open` request as the body, and the page's
/// channel in the header `ncdb-channel`. Starts the page's session and
/// answers its handle; the answer to `open`, and everything the core sends
/// the session from then on, comes through the channel.
#[tauri::command]
async fn open<R: Runtime>(
    webview: Webview<R>,
    request: Request<'_>,
    plugin: State<'_, Plugin>,
) -> Result<u64, String> {
    let page = webview.url().map_err(|error| error.to_string())?;
    let dev_url = webview.config().build.dev_url.clone();
    if !origin::is_own(&page, dev_url.as_ref(), tauri::is_dev()) {
        return Err(texts::NOT_THE_APPS_ORIGIN.into());
    }
    let body = raw(&request)?;
    let channel: Channel<Response> = header(&request, "ncdb-channel")
        .and_then(|id| JavaScriptChannelId::from_str(id).ok())
        .ok_or(texts::NOT_RAW)?
        .channel_on(webview.clone());
    let sink: Sink = Arc::new(move |bytes| {
        let _ = channel.send(Response::new(bytes));
    });
    let window = webview.window();
    Ok(plugin
        .host
        .open(webview.label(), window.label(), body, sink))
}

/// `delete_database`: the bridge's `deleteDatabase` request as the body
/// (NOC-531). Answers the bridge's answer as raw bytes: the database is
/// deleted, or refused, as one a window has open is.
#[tauri::command]
async fn delete_database<R: Runtime>(
    webview: Webview<R>,
    request: Request<'_>,
    plugin: State<'_, Plugin>,
) -> Result<Response, String> {
    let page = webview.url().map_err(|error| error.to_string())?;
    let dev_url = webview.config().build.dev_url.clone();
    if !origin::is_own(&page, dev_url.as_ref(), tauri::is_dev()) {
        return Err(texts::NOT_THE_APPS_ORIGIN.into());
    }
    let body = raw(&request)?;
    Ok(Response::new(plugin.host.delete_database(body).await))
}

/// `call`: one bridge request as the body, with the session's handle in
/// `ncdb-session` and its number in the page's order in `ncdb-seq`; or,
/// with `ncdb-flushed: n` and no body, the page wrote what it held for
/// the close `n`; or, with `ncdb-end`, the session ends. Returns at once;
/// the answer comes through the session's channel.
#[tauri::command]
fn call<R: Runtime>(
    webview: Webview<R>,
    request: Request<'_>,
    plugin: State<'_, Plugin>,
) -> Result<(), String> {
    let refused = |_| String::from(texts::NO_SUCH_SESSION);
    let handle = number(&request, "ncdb-session").ok_or(texts::NO_SUCH_SESSION)?;
    if header(&request, "ncdb-end").is_some() {
        return plugin.host.end(webview.label(), handle).map_err(refused);
    }
    let seq = number(&request, "ncdb-seq").ok_or(texts::NO_SUCH_SESSION)?;
    match number(&request, "ncdb-flushed") {
        Some(closing) => plugin
            .host
            .flushed(webview.label(), handle, seq, closing)
            .map_err(refused),
        None => plugin
            .host
            .call(webview.label(), handle, seq, raw(&request)?)
            .map_err(refused),
    }
}
