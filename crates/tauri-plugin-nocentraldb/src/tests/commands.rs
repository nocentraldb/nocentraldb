//! The plugin's commands on Tauri's mock runtime, as a page calls them
//! (RFC 0020, "The security boundary").

use std::collections::BTreeMap;

use tauri::ipc::{CallbackFn, InvokeBody, RuntimeAuthority};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::utils::acl::manifest::Manifest;
use tauri::utils::acl::resolved::Resolved;
use tauri::utils::acl::{Commands, Permission, PermissionSet, Scopes};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::{Dir, open_request};
use crate::{Builder, texts};

/// A mock app with the plugin, whose capability grants `nocentraldb:default`
/// to every window, local and remote pages alike.
pub(super) fn app(dir: &Dir) -> App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    *context.runtime_authority_mut() = RuntimeAuthority::new(
        BTreeMap::from([("nocentraldb".into(), manifest())]),
        Resolved::default(),
    );
    let app = mock_builder()
        .plugin(Builder::new().dir(&dir.0).key_files(&dir.0).build())
        .build(context)
        .expect("the app builds");
    app.add_capability(
        r#"{"identifier": "test", "windows": ["*"], "permissions": ["nocentraldb:default"],
            "remote": {"urls": ["https://*"]}}"#,
    )
    .expect("the capability");
    app
}

/// The plugin's permissions, as its build script generates them from
/// permissions/default.toml.
fn manifest() -> Manifest {
    let allow = |command: &str| {
        let identifier = format!("allow-{}", command.replace('_', "-"));
        (
            identifier.clone(),
            Permission {
                version: None,
                identifier,
                description: None,
                commands: Commands {
                    allow: vec![command.into()],
                    deny: Vec::new(),
                },
                scope: Scopes::default(),
                platforms: None,
            },
        )
    };
    Manifest {
        default_permission: Some(PermissionSet {
            identifier: "default".into(),
            description: String::new(),
            permissions: vec![
                "allow-open".into(),
                "allow-call".into(),
                "allow-delete-database".into(),
            ],
        }),
        permissions: BTreeMap::from([allow("open"), allow("call"), allow("delete_database")]),
        permission_sets: BTreeMap::new(),
        global_scope_schema: None,
    }
}

pub(super) fn window(
    app: &App<MockRuntime>,
    label: &str,
    url: WebviewUrl,
) -> WebviewWindow<MockRuntime> {
    WebviewWindowBuilder::new(app, label, url)
        .build()
        .expect("the window builds")
}

/// Invokes the plugin's `command` with `body` and `headers`.
fn invoke(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: InvokeBody,
    headers: &[(&'static str, &str)],
) -> Result<String, String> {
    let mut map = tauri::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(*name, value.parse().unwrap());
    }
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: format!("plugin:nocentraldb|{command}"),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: window.url().unwrap(),
            body,
            headers: map,
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map(|body| format!("{body:?}"))
    .map_err(|error| error.as_str().unwrap_or_default().to_owned())
}

#[test]
fn a_remote_page_is_refused_whatever_it_is_granted() {
    let dir = Dir::new("remote");
    let app = app(&dir);
    let remote = window(
        &app,
        "remote",
        WebviewUrl::External("https://example.com/".parse().unwrap()),
    );
    let refused = invoke(
        &remote,
        "open",
        InvokeBody::Raw(open_request("notes")),
        &[("ncdb-channel", "__CHANNEL__:7")],
    );
    assert_eq!(refused, Err(texts::NOT_THE_APPS_ORIGIN.to_owned()));
}

#[test]
fn the_apps_own_page_opens_and_gets_a_handle() {
    let dir = Dir::new("own");
    let app = app(&dir);
    let main = window(&app, "main", WebviewUrl::App("index.html".into()));
    let handle = invoke(
        &main,
        "open",
        InvokeBody::Raw(open_request("notes")),
        &[("ncdb-channel", "__CHANNEL__:7")],
    );
    assert!(handle.is_ok(), "{handle:?}");
}

#[test]
fn open_takes_raw_bytes_and_a_channel() {
    let dir = Dir::new("raw");
    let app = app(&dir);
    let main = window(&app, "main", WebviewUrl::App("index.html".into()));
    let json = invoke(&main, "open", InvokeBody::Json(serde_json::json!({})), &[]);
    assert_eq!(json, Err(texts::NOT_RAW.to_owned()));
    let no_channel = invoke(&main, "open", InvokeBody::Raw(open_request("notes")), &[]);
    assert_eq!(no_channel, Err(texts::NOT_RAW.to_owned()));
}

#[test]
fn a_call_names_a_session_of_its_own_page() {
    let dir = Dir::new("call");
    let app = app(&dir);
    let main = window(&app, "main", WebviewUrl::App("index.html".into()));
    let other = window(&app, "other", WebviewUrl::App("index.html".into()));
    let handle = invoke(
        &main,
        "open",
        InvokeBody::Raw(open_request("notes")),
        &[("ncdb-channel", "__CHANNEL__:7")],
    )
    .expect("opened");
    let handle = handle
        .trim_matches(|c: char| !c.is_ascii_digit())
        .to_owned();
    let call = InvokeBody::Raw(super::request(2, "spaces.list", super::map(&[])));
    let headers = [("ncdb-session", handle.as_str()), ("ncdb-seq", "1")];
    assert!(invoke(&main, "call", call.clone(), &headers).is_ok());
    assert_eq!(
        invoke(&other, "call", call.clone(), &headers),
        Err(texts::NO_SUCH_SESSION.to_owned())
    );
    assert_eq!(
        invoke(&main, "call", call, &[("ncdb-seq", "2")]),
        Err(texts::NO_SUCH_SESSION.to_owned())
    );
}
