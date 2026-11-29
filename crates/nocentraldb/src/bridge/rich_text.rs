//! The bridge's calls for the TypeScript SDK's rich-text editor binding
//! (RFC 0013, "An editor: the binding"; NOC-461), as the module docs of
//! [`super`] list them. The bridge keeps each binding's lease by a handle,
//! and gives every lease back when the database closes.

use std::collections::BTreeMap;

use ncdb_core::cbor::Value;

use super::{Failed, entries, get, invalid, object_id, space_id, text};
use crate::db::Db;
use crate::error::{Error, ErrorCode};
use crate::rich_text::{self, Binding, RichTextUpdate};

/// The reason a binding is read-only for a member of another account than
/// the space's creating account: the name of `RichTextOtherAccount`.
const READ_ONLY_OTHER_ACCOUNT: &str = "richTextOtherAccount";

/// The bindings open in the worker, by handle.
#[derive(Default)]
pub(super) struct Bindings {
    open: BTreeMap<u64, Binding>,
    next: u64,
}

impl Bindings {
    /// `richText.open` `{"space": id, "collection": text, "id": id,
    /// "field": text}`, with `"client": n` to ask for that client id while
    /// no writer holds it (NOC-647): leases a client id for the field and answers
    /// `{"lease": n, "client": n, "clock": n, "writable": bool, "state":
    /// bytes, "member": id}`, the field's document as a Yjs update, and `"readOnly":
    /// "richTextOtherAccount"` when the member writes there as another
    /// account than the space's creating account (RFC 0013, "A member of
    /// another account"). An object the copy does not hold is `notFound`, a
    /// field that is not rich text `invalidValue`.
    pub(super) fn open(&mut self, db: &Db, args: &Value) -> Result<Value, Failed> {
        let space = space_id(args)?;
        let (collection, field) = (text(args, "collection")?, text(args, "field")?);
        let object = object_id(args, "id")?;
        let mut inner = db.lock();
        held(&inner, space)?;
        let prefer = match get(args, "client") {
            None => None,
            Some(Value::Unsigned(client)) => Some(*client),
            Some(_) => return Err(invalid(crate::texts::bridge::argument_is_anumber("client"))),
        };
        let avoid = clients(args, "avoid")?;
        let opened = rich_text::open_preferring(
            &mut inner, space, collection, object, field, prefer, &avoid,
        )?;
        self.next += 1;
        let lease = opened.binding.lease;
        self.open.insert(self.next, opened.binding);
        let mut answer = vec![
            ("lease", Value::Unsigned(self.next)),
            ("client", Value::Unsigned(lease.client)),
            ("clock", Value::Unsigned(lease.clock)),
            ("writable", Value::Bool(opened.writable)),
            ("state", Value::Bytes(opened.document)),
            // The member an outbox entry names (NOC-655).
            (
                "member",
                Value::Text(crate::id::MemberId(inner.member.key().id()).to_string()),
            ),
        ];
        if opened.other_account {
            answer.push(("readOnly", Value::Text(READ_ONLY_OTHER_ACCOUNT.into())));
        }
        Ok(entries(answer))
    }

    /// `richText.pull` `{"lease": n, "stateVector": bytes}`: the part of
    /// the field's document a binding with that Yjs state vector does not
    /// hold, as a Yjs update in bytes.
    pub(super) fn pull(&self, db: &Db, args: &Value) -> Result<Value, Failed> {
        let binding = self.binding(args)?;
        let state_vector = bytes(args, "stateVector")?;
        let inner = db.lock();
        let document = rich_text::document(
            &inner,
            binding.space,
            &binding.collection,
            binding.object,
            &binding.field,
        )?;
        rich_text::missing(&document, state_vector)
            .map(Value::Bytes)
            .ok_or_else(|| invalid(crate::texts::bridge::NOT_ASTATE_VECTOR))
    }

    /// `richText.write` `{"lease": n, "update": bytes}`: writes the Yjs
    /// update as one change, under the binding's client id, and answers
    /// `{"change": id}`. A reader is `notAllowed`; an update that would
    /// park on fold is `invalidValue`, and nothing is written.
    pub(super) async fn write(&self, db: &Db, args: &Value) -> Result<Value, Failed> {
        let binding = self.binding(args)?.clone();
        let update = RichTextUpdate {
            update: bytes(args, "update")?.to_vec(),
            client: binding.lease.client,
            nonce: binding.lease.nonce,
        };
        let space = db.spaces().get(binding.space).await?;
        let value = update.value();
        let written = space
            .update(
                &binding.collection,
                binding.object,
                [(binding.field.as_str(), value)],
            )
            .await?;
        Ok(entries([(
            "change",
            Value::Text(written.change.to_string()),
        )]))
    }

    /// `richText.replay` `{"space": id, "collection": text, "id": id,
    /// "field": text, "client": n, "update": bytes, "member": id}`: writes an edit that
    /// waited in a page's outbox, under the client id it was typed under,
    /// with that id's nonce from the table of client ids (RFC 0013, "When
    /// the page goes away: the outbox"; NOC-655). Answers `{"outcome":
    /// "written"}`, with `"change": id` unless the document held it all
    /// already; `{"outcome": "clientIdTaken"}` when a binding or an
    /// agent's lease holds the client id; `{"outcome": "unreadable"}` for
    /// an entry of another member, a client id this member never leased
    /// for the field, or bytes that are no update. A write the core refuses fails as `richText.write`
    /// does. No writer holds the client id afterwards.
    pub(super) async fn replay(&self, db: &Db, args: &Value) -> Result<Value, Failed> {
        let space = space_id(args)?;
        let (collection, field) = (text(args, "collection")?, text(args, "field")?);
        let object = object_id(args, "id")?;
        let client = match get(args, "client") {
            Some(Value::Unsigned(client)) => *client,
            _ => return Err(invalid(crate::texts::bridge::argument_is_anumber("client"))),
        };
        let update = bytes(args, "update")?.to_vec();
        let outcome = |outcome: &str| entries([("outcome", Value::Text(outcome.into()))]);
        let named = match get(args, "member") {
            None => None,
            Some(Value::Text(member)) => Some(member.clone()),
            Some(_) => return Err(invalid(crate::texts::bridge::NOT_AMEMBER_ID)),
        };
        let taken = self.open.values().any(|binding| {
            binding.space == space
                && binding.object == object
                && binding.collection == collection
                && binding.field == field
                && binding.lease.client == client
        });
        let (lease, adds) = {
            let mut inner = db.lock();
            held(&inner, space)?;
            let member = crate::id::MemberId(inner.member.key().id()).to_string();
            if named.is_some_and(|named| named != member) {
                return Ok(outcome("unreadable"));
            }
            if taken
                || crate::rich_text_agent::holds(&inner, space, collection, object, field, client)
            {
                return Ok(outcome("clientIdTaken"));
            }
            let Some(lease) = inner
                .view
                .rich_text_client(space.0, collection, object.0, field, client)
                .map_err(crate::error::storage)?
            else {
                return Ok(outcome("unreadable"));
            };
            let document = rich_text::document(&inner, space, collection, object, field)?;
            (lease, rich_text::adds(&document, &update))
        };
        let binding = Binding {
            space,
            collection: collection.to_owned(),
            object,
            field: field.to_owned(),
            lease,
        };
        let release = |db: &Db| rich_text::release(&mut db.lock(), &binding);
        let Some(adds) = adds else {
            return Ok(outcome("unreadable"));
        };
        if !adds {
            release(db)?;
            return Ok(outcome("written"));
        }
        let value = RichTextUpdate {
            update,
            client,
            nonce: lease.nonce,
        }
        .value();
        let written = db
            .spaces()
            .get(space)
            .await?
            .update(collection, object, [(field, value)])
            .await;
        release(db)?;
        Ok(entries([
            ("outcome", Value::Text("written".into())),
            ("change", Value::Text(written?.change.to_string())),
        ]))
    }

    /// `richText.close` `{"lease": n}`: gives the binding's client id
    /// back, with the clock it reached. Answers `null`.
    pub(super) fn close(&mut self, db: &Db, args: &Value) -> Result<Value, Failed> {
        self.binding(args)?;
        let handle = lease(args)?;
        let binding = self
            .open
            .remove(&handle)
            .ok_or_else(|| no_binding(handle))?;
        rich_text::release(&mut db.lock(), &binding)?;
        Ok(Value::Null)
    }

    /// Gives every open binding's client id back, before the database
    /// closes.
    pub(super) fn close_all(&mut self, db: &Db) {
        let mut inner = db.lock();
        for binding in std::mem::take(&mut self.open).values() {
            let _ = rich_text::release(&mut inner, binding);
        }
    }

    /// The binding of the handle `{"lease": n}`. A call names its client
    /// id beside it, `"client": n`, and a handle whose binding holds
    /// another one takes nothing: once the tab that owns the database runs
    /// a new worker (NOC-332), a handle of the stopped worker may name
    /// another binding in the new one (NOC-647).
    fn binding(&self, args: &Value) -> Result<&Binding, Failed> {
        let handle = lease(args)?;
        let binding = self.open.get(&handle).ok_or_else(|| no_binding(handle))?;
        match get(args, "client") {
            None => Ok(binding),
            Some(Value::Unsigned(client)) if *client == binding.lease.client => Ok(binding),
            Some(_) => Err(no_binding(handle)),
        }
    }
}

/// `richText.read` `{"space": id, "collection": text, "id": id, "field":
/// text}`: the field's Markdown with a version for an agent's anchored
/// edits (RFC 0013, "An agent: anchored edits"; NOC-464), `{"markdown":
/// text, "version": text}`, the version as 32 hex digits.
pub(super) async fn read(db: &Db, args: &Value) -> Result<Value, Failed> {
    let space = db.spaces().get(space_id(args)?).await?;
    let (collection, field) = (text(args, "collection")?, text(args, "field")?);
    let reading = space
        .read_rich_text(collection, object_id(args, "id")?, field)
        .await?;
    let version: String = reading
        .version()
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(entries([
        ("markdown", Value::Text(reading.markdown().to_owned())),
        ("version", Value::Text(version)),
    ]))
}

/// The value of `{"$edit": {"version": text, "edits": [edit]}}`: an
/// agent's anchored edits at the version `richText.read` answered, each
/// `{"quote": text, "replacement": text}`, `{"after": text, "insert":
/// text}` or `{"append": text}`, as `RichTextEdit`'s `replace`,
/// `insert_after` and `append`, and `"avoid": [n]`, the client ids the
/// agent's first lease of the field must not take (NOC-655). Anything else
/// is `invalidValue`.
pub(super) fn edit(edit: &Value) -> Result<crate::Value, Failed> {
    let malformed = || invalid(crate::texts::bridge::NOT_AN_ANCHORED_EDIT);
    let version = match get(edit, "version") {
        Some(Value::Text(hex)) => version(hex).ok_or_else(malformed)?,
        _ => return Err(malformed()),
    };
    let Some(Value::Array(edits)) = get(edit, "edits") else {
        return Err(malformed());
    };
    let words = |entry: &Value, keys: &[&str]| -> Option<Vec<String>> {
        let Value::Map(map) = entry else { return None };
        if map.len() != keys.len() {
            return None;
        }
        keys.iter()
            .map(|key| match get(entry, key) {
                Some(Value::Text(text)) => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let mut made = crate::RichTextEdit::at(&version);
    made.avoid = clients(edit, "avoid")?;
    for entry in edits {
        made = if let Some([quote, replacement]) =
            words(entry, &["quote", "replacement"]).as_deref()
        {
            made.replace(quote, replacement)
        } else if let Some([quote, insert]) = words(entry, &["after", "insert"]).as_deref() {
            made.insert_after(quote, insert)
        } else if let Some([markdown]) = words(entry, &["append"]).as_deref() {
            made.append(markdown)
        } else {
            return Err(malformed());
        };
    }
    Ok(made.into())
}

/// The version of 32 lowercase hex digits.
fn version(hex: &str) -> Option<crate::RichTextVersion> {
    if hex.len() != 32 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (k, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * k..2 * k + 2], 16).ok()?;
    }
    Some(crate::RichTextVersion::from_bytes(bytes))
}

/// The space must be one the member holds.
fn held(inner: &crate::db::Inner, space: crate::id::SpaceId) -> Result<(), Failed> {
    match inner.spaces.contains_key(&space.0) {
        true => Ok(()),
        false => Err(Error::new(
            ErrorCode::NotFound,
            crate::texts::error::no_such_space(space),
        )
        .into()),
    }
}

fn lease(args: &Value) -> Result<u64, Failed> {
    match get(args, "lease") {
        Some(Value::Unsigned(handle)) => Ok(*handle),
        _ => Err(invalid(crate::texts::bridge::argument_is_anumber("lease"))),
    }
}

/// The client ids of `key`, an array of numbers; none when it is absent.
fn clients(args: &Value, key: &str) -> Result<Vec<u64>, Failed> {
    match get(args, key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Unsigned(client) => Ok(*client),
                _ => Err(invalid(crate::texts::bridge::argument_is_anumber(key))),
            })
            .collect(),
        Some(_) => Err(invalid(crate::texts::bridge::argument_is_anumber(key))),
    }
}

fn bytes<'a>(args: &'a Value, key: &str) -> Result<&'a [u8], Failed> {
    match get(args, key) {
        Some(Value::Bytes(bytes)) => Ok(bytes),
        _ => Err(invalid(crate::texts::bridge::argument_is_bytes(key))),
    }
}

fn no_binding(handle: u64) -> Failed {
    invalid(crate::texts::bridge::no_such_binding(handle))
}
