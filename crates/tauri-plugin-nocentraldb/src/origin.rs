//! Which pages may call the plugin: only the app's own (RFC 0020, "The
//! security boundary"; NOC-669, Q7). A capability can grant a plugin to
//! remote URLs too; the plugin refuses them whatever it grants, since a
//! page loaded from the internet can change without a release.

use tauri::Url;

/// Whether `page` is of the app's own origin: its bundled frontend, which
/// Tauri serves at `tauri://localhost` on Linux and macOS and at
/// `http(s)://tauri.localhost` on Windows, or, in a development build
/// only, the origin of `dev_url`.
pub(crate) fn is_own(page: &Url, dev_url: Option<&Url>, development: bool) -> bool {
    let bundled = match page.scheme() {
        "tauri" => page.host_str() == Some("localhost"),
        "http" | "https" => page.host_str() == Some("tauri.localhost") && page.port().is_none(),
        _ => false,
    };
    bundled || (development && dev_url.is_some_and(|dev| dev.origin() == page.origin()))
}
