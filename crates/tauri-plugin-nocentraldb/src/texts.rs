//! The plugin's own messages to a page.

/// A panic in the native core while it answered a call (RFC 0020, "What
/// no longer applies from the browser").
pub(crate) const CORE_FAILED: &str =
    "the native core failed while it answered a call: open the database again";

/// `open` from a page that is not of the app's own origin (RFC 0020, "The
/// security boundary").
pub(crate) const NOT_THE_APPS_ORIGIN: &str = "tauri-plugin-nocentraldb answers only the app's own pages, its bundled frontend or the devUrl of a development build, never a remote page";

/// A request without the session handle or number it needs, or with a
/// handle that is not one of this page's sessions.
pub(crate) const NO_SUCH_SESSION: &str = "not a session of this page: open the database first";

/// A request whose body is not raw bytes or whose channel is missing.
pub(crate) const NOT_RAW: &str =
    "a request to tauri-plugin-nocentraldb is raw bytes, as @nocentraldb/sdk/tauri sends it";
