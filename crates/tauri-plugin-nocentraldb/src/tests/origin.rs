//! Which pages may call the plugin (RFC 0020, "The security boundary").

use crate::origin::is_own;
use tauri::Url;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn the_bundled_frontend_is_the_apps_own_on_every_platform() {
    for page in [
        "tauri://localhost/index.html",
        "http://tauri.localhost/",
        "https://tauri.localhost/app/page.html",
    ] {
        assert!(is_own(&url(page), None, false), "{page}");
    }
}

#[test]
fn a_remote_page_is_refused() {
    for page in [
        "https://example.com/",
        "https://tauri.localhost.example.com/",
        "http://tauri.localhost:8080/",
        "tauri://example.com/",
        "file:///tmp/page.html",
        "asset://localhost/x",
    ] {
        assert!(!is_own(&url(page), None, true), "{page}");
    }
}

#[test]
fn the_dev_url_is_the_apps_own_only_in_a_development_build() {
    let dev = url("http://localhost:1420/");
    let page = url("http://localhost:1420/index.html");
    assert!(is_own(&page, Some(&dev), true));
    assert!(!is_own(&page, Some(&dev), false));
    assert!(!is_own(&url("http://localhost:1421/"), Some(&dev), true));
}
