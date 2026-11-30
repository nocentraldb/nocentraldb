//! Generates the permissions of the plugin's two commands, which the
//! default permission `nocentraldb:default` allows (RFC 0020, "The security
//! boundary").

const COMMANDS: &[&str] = &["open", "call"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
