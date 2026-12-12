//! The example's calls, exported to the JavaScript of a dedicated worker
//! with wasm-bindgen (`web/worker.js`). Each call returns a promise; a
//! failure rejects it with an `Error` whose message starts with the SDK's
//! error code.
//!
//! The SDK's futures are not `Send` here and need no runtime: each call
//! awaits on the worker's event loop through `wasm_bindgen_futures`, with
//! a clone of the database, which shares its state.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Promise};
use nocentraldb::{Db, PairingRequest, SpaceId};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;

use crate::tasks::{self, Failed, Requests};

/// A rejection of a promise, from the text of a failure.
fn rejected(failed: Failed) -> JsValue {
    JsError::new(&failed).into()
}

/// Runs `call` and resolves its promise with what it returns.
fn promise<F>(call: F) -> Promise
where
    F: std::future::Future<Output = Result<JsValue, Failed>> + 'static,
{
    future_to_promise(async move { call.await.map_err(rejected) })
}

/// This device's database, on OPFS.
#[wasm_bindgen]
pub struct Device {
    db: Db,
    /// The account's pairing requests, while this device follows them.
    requests: Rc<RefCell<Option<Requests>>>,
}

#[wasm_bindgen]
impl Device {
    /// Opens the database, syncing with `relay` when given; with
    /// `pairing`, as a new device that waits to be paired.
    pub async fn open(relay: Option<String>, pairing: bool) -> Result<Device, JsValue> {
        let db = tasks::open(relay.as_deref(), pairing)
            .await
            .map_err(rejected)?;
        Ok(Device {
            db,
            requests: Rc::default(),
        })
    }

    /// Deletes this device's closed database with its keys (`close` it
    /// first); with `discard_unconfirmed`, also when it holds changes no
    /// relay confirmed.
    #[wasm_bindgen(js_name = deleteDatabase)]
    pub fn delete_database(discard_unconfirmed: bool) -> Promise {
        promise(async move {
            tasks::delete(discard_unconfirmed).await?;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// This device's invitation, as text.
    pub fn invitation(&self) -> Promise {
        let db = self.db.clone();
        promise(async move { Ok(db.invitation().await.to_string().into()) })
    }

    /// The identity of this device's account, 64 hexadecimal digits, or
    /// `null` while it waits to be paired.
    pub fn identity(&self) -> Option<String> {
        self.db.account().identity()
    }

    /// Creates a space; resolves to its id.
    #[wasm_bindgen(js_name = createSpace)]
    pub fn create_space(&self) -> Promise {
        let db = self.db.clone();
        promise(async move {
            let space = db.spaces().create().await.map_err(tasks::failed)?;
            Ok(space.id().to_string().into())
        })
    }

    /// Adds an open task to the space `space`; resolves to its id.
    #[wasm_bindgen(js_name = addTask)]
    pub fn add_task(&self, space: String, title: String) -> Promise {
        let db = self.db.clone();
        promise(async move {
            let space: SpaceId = space.parse().map_err(|e| format!("InvalidValue: {e}"))?;
            Ok(tasks::add(&db, space, &title).await?.to_string().into())
        })
    }

    /// The titles of the open tasks, read through the index `byStatus`.
    #[wasm_bindgen(js_name = openTitles)]
    pub fn open_titles(&self) -> Promise {
        let db = self.db.clone();
        promise(async move { Ok(strings(tasks::open_titles(&db).await?)) })
    }

    /// Resolves once the relay confirmed every change of this device.
    #[wasm_bindgen(js_name = untilSynced)]
    pub fn until_synced(&self) -> Promise {
        let db = self.db.clone();
        promise(async move {
            tasks::until_synced(&db).await;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Resolves once the index lists an open task titled `title`.
    #[wasm_bindgen(js_name = untilListed)]
    pub fn until_listed(&self, title: String) -> Promise {
        let db = self.db.clone();
        promise(async move {
            tasks::until_listed(&db, &title).await?;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Asks the account `identity` to pair this device, through the
    /// relay's pairing mailbox; resolves to the request.
    #[wasm_bindgen(js_name = requestPairing)]
    pub fn request_pairing(&self, identity: String) -> Promise {
        let db = self.db.clone();
        promise(async move {
            let request = db
                .account()
                .request_pairing(&identity)
                .await
                .map_err(tasks::failed)?;
            Ok(Request { request }.into())
        })
    }

    /// Follows the account's pairing requests, so that the relay holds the
    /// account's mailbox for a new device to post to.
    #[wasm_bindgen(js_name = followPairing)]
    pub fn follow_pairing(&self) -> Result<(), JsValue> {
        let requests = tasks::follow_pairing(&self.db).map_err(rejected)?;
        *self.requests.borrow_mut() = Some(requests);
        Ok(())
    }

    /// Accepts the next pairing request with the two of `words` its
    /// challenge asks for, then stops following; resolves to the number of
    /// spaces the new device was added to.
    #[wasm_bindgen(js_name = acceptPairing)]
    pub fn accept_pairing(&self, words: Vec<String>) -> Promise {
        let followed = self.requests.borrow_mut().take();
        promise(async move {
            let mut requests =
                followed.ok_or("NotAllowed: follow the pairing requests first".to_owned())?;
            let added = tasks::accept_pairing(&mut requests, &words).await?;
            Ok(JsValue::from(added as u32))
        })
    }
}

/// A pairing request this device posted.
#[wasm_bindgen]
pub struct Request {
    request: PairingRequest,
}

#[wasm_bindgen]
impl Request {
    /// The 32 words of this device's fingerprint, which the person types
    /// two of into a device of the account.
    pub fn words(&self) -> Array {
        strings(self.request.fingerprint_words().map(str::to_owned).to_vec()).into()
    }

    /// Resolves once a device of the account accepted the request.
    pub fn completed(self) -> Promise {
        promise(async move {
            self.request.completed().await.map_err(tasks::failed)?;
            Ok(JsValue::UNDEFINED)
        })
    }
}

/// `list` as a JavaScript array of strings.
fn strings(list: Vec<String>) -> JsValue {
    list.into_iter()
        .map(JsValue::from)
        .collect::<Array>()
        .into()
}
