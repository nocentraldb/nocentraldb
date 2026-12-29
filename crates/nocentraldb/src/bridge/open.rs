//! The bridge's `open` of a database that this session alone holds: in
//! memory, or in the browser at a name on OPFS, with the options the call
//! names (module doc of [`super`]).

use ncdb_core::cbor::Value;

use super::{Bridge, Failed, asks, files, get, invalid, text};
use crate::db::{Db, OpenOptions};

impl Bridge {
    /// Opens a database of this session alone: in memory, or in the
    /// browser at a name on OPFS.
    pub(super) async fn open_alone(&mut self, args: &Value) -> Result<(Db, asks::Asks), Failed> {
        let mut options = OpenOptions::new(text(args, "lock")?);
        match (get(args, "inMemory"), get(args, "name")) {
            (Some(Value::Bool(true)), None) => options = options.in_memory(),
            #[cfg(target_arch = "wasm32")]
            (None | Some(Value::Bool(false)), Some(Value::Text(name))) => {
                options = options.browser(name)
            }
            _ => {
                return Err(invalid(crate::texts::bridge::OPEN_TAKES_IN_MEMORY_OR_NAME));
            }
        }
        let asks = asks::Asks::default();
        // A page opens every database the bridge opens (NOC-757).
        options.page = true;
        if let Some(policy) = files::policy(args)? {
            options = options.files(policy);
        }
        match get(args, "relay") {
            Some(Value::Text(relay)) => options = options.relay(relay),
            Some(Value::Bool(true)) => {
                options.relay = Some(crate::relay::Relay::given(asks.relay()));
                asks.hold(self.session, asks::RELAY);
            }
            _ => {}
        }
        if let Some(Value::Unsigned(millis)) = get(args, "connectAfter") {
            options.connect_after = Some(std::time::Duration::from_millis(*millis));
        }
        if let Some(Value::Bool(true)) = get(args, "pairing") {
            options = options.pairing();
        }
        if let Some(Value::Text(words)) = get(args, "recover") {
            options = options.recover(words);
        }
        if let Some(Value::Bool(true)) = get(args, "admission") {
            options.admission = Some(asks.fetch());
            asks.hold(self.session, asks::ADMISSION);
        }
        Ok((Db::open(options).await?, asks))
    }
}
