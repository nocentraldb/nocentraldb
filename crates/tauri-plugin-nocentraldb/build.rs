//! Generates the permissions of the plugin's three commands, which the
//! default permission `nocentraldb:default` allows (RFC 0020, "The security
//! boundary").

const COMMANDS: &[&str] = &["open", "call", "delete_database"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
