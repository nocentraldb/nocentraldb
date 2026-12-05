//! The command `delete_database` (NOC-531): the app's own page deletes a
//! closed database of the app with its keys, and gets the bridge's answer
//! in the command's answer; a database a window has open is refused, and
//! so is a page of another origin.

use nocentraldb::bridge::cbor::{self, Value};
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindow};

use super::commands::{app, window};
use super::{Dir, field, map, open_request, request, text};
use crate::texts;

/// The bridge's `deleteDatabase` request for `name`.
fn delete_request(name: &str) -> Vec<u8> {
    request(1, "deleteDatabase", map(&[("name", text(name))]))
}

/// Invokes `command` with the raw `body`: the decoded answer, or the
/// command's refusal.
fn invoke(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: Vec<u8>,
    headers: &[(&'static str, &str)],
) -> Result<Value, String> {
    let mut map = tauri::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(*name, value.parse().unwrap());
    }
    let answer = get_ipc_response(
        window,
        InvokeRequest {
            cmd: format!("plugin:nocentraldb|{command}"),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: window.url().unwrap(),
            body: InvokeBody::Raw(body),
            headers: map,
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map_err(|error| error.as_str().unwrap_or_default().to_owned())?;
    match answer {
        InvokeResponseBody::Raw(bytes) => Ok(cbor::decode(&bytes).expect("CBOR")),
        InvokeResponseBody::Json(json) => Ok(text(&json)),
    }
}

/// The error code of a bridge answer, if it is an error.
fn code(answer: &Value) -> Option<&str> {
    match field(field(answer, "error")?, "code")? {
        Value::Text(code) => Some(code),
        _ => None,
    }
}

#[test]
fn the_apps_page_deletes_a_closed_database_with_its_key_file() {
    let dir = Dir::new("delete");
    let app = app(&dir);
    let main = window(&app, "main", WebviewUrl::App("index.html".into()));
    let options = nocentraldb::OpenOptions::new(super::LOCK)
        .path(dir.0.join("notes"))
        .key_file(dir.0.join("notes.keys"));
    let db = tauri::async_runtime::block_on(nocentraldb::Db::open(options)).unwrap();
    drop(db);

    let answer = invoke(&main, "delete_database", delete_request("notes"), &[]).unwrap();

    assert_eq!(field(&answer, "ok"), Some(&Value::Null), "{answer:?}");
    assert!(!dir.0.join("notes").exists());
    assert!(!dir.0.join("notes.keys").exists());
}

#[test]
fn a_database_a_window_has_open_is_refused() {
    let dir = Dir::new("delete-open");
    let app = app(&dir);
    let main = window(&app, "main", WebviewUrl::App("index.html".into()));
    invoke(
        &main,
        "open",
        open_request("notes"),
        &[("ncdb-channel", "__CHANNEL__:7")],
    )
    .expect("opened");
    // The session opens in the background; wait for its database.
    let start = std::time::Instant::now();
    while !dir.0.join("notes").join("nocentraldb.sqlite").exists() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let answer = invoke(&main, "delete_database", delete_request("notes"), &[]).unwrap();

    assert_eq!(code(&answer), Some("invalidValue"), "{answer:?}");
    assert!(dir.0.join("notes").join("nocentraldb.sqlite").exists());
}

#[test]
fn a_remote_page_is_refused_whatever_it_is_granted() {
    let dir = Dir::new("delete-remote");
    let app = app(&dir);
    let remote = window(
        &app,
        "remote",
        WebviewUrl::External("https://example.com/".parse().unwrap()),
    );
    let refused = invoke(&remote, "delete_database", delete_request("notes"), &[]);
    assert_eq!(refused, Err(texts::NOT_THE_APPS_ORIGIN.to_owned()));
}
