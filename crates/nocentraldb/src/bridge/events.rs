//! The events the worker sends unasked (NOC-176): the folds, the sync
//! status and the status of each space the SDK follows, as the module
//! docs of [`super`] describe them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use ncdb_core::cbor::{self, Key, Value};

use super::{entries, lower_camel, role_name};
use crate::account::AccountSpaceList;
use crate::durability::Durability;
use crate::id::{ChangeId, SpaceId};
use crate::list::{SpaceInfo, SpaceModel};
use crate::status::SpaceStatus;
use crate::subscribe::FoldFeed;
use crate::sync::time::sleep;
use crate::sync::{Connection, SyncStatus, Watch};
use crate::view_report::ViewStatus;

/// The events of a database (NOC-176): after each fold, the space and
/// the collections it touched, so that the TypeScript SDK re-runs what its
/// subscriptions follow (RFC 0009, "Subscribe"), and the sync status
/// whenever it changed. Names, ids and counts, never values.
#[derive(Clone)]
pub struct Events {
    pub(super) feed: FoldFeed,
    pub(super) sync: Arc<Mutex<Watch<SyncStatus>>>,
    /// The spaces whose status the SDK follows.
    pub(super) spaces: Arc<Mutex<BTreeMap<SpaceId, Watch<SpaceStatus>>>>,
    /// The space list, once `spaces.follow` asked for it (NOC-315).
    pub(super) list: Arc<Mutex<Option<Watch<Vec<SpaceInfo>>>>>,
    /// The account's spaces, once `account.followSpaces` asked for them
    /// (NOC-1048).
    pub(super) account_spaces: Arc<Mutex<Option<Watch<AccountSpaceList>>>>,
    /// The durability of the copy (NOC-315).
    pub(super) durability: Arc<Mutex<Watch<Durability>>>,
    /// The view's report (NOC-315).
    pub(super) view: Arc<Mutex<Watch<ViewStatus>>>,
    /// The sync's asks for an admission (RFC 0015) and for the relay URL
    /// (NOC-496), for the SDK to answer.
    pub(super) asks: super::asks::Asks,
    /// The session these events go to, which gets the asks it holds.
    pub(super) session: u64,
    /// Pairing through the mailbox: the calls that run on their own, and
    /// the open requests the SDK follows (NOC-732).
    pub(super) pairing: super::pairing::Pairing,
    /// The stored files whose state the SDK follows, and the loads.
    pub(super) files: super::file_watches::Watches,
    /// The stored-file calls that run on their own.
    pub(super) file_jobs: super::file_jobs::Jobs,
}

/// How often the events look again for the relay's answers that another
/// handle of the same file recorded (NOC-914). Each look reads SQLite's
/// data version once per watch, and the counts only when it changed.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The guarded value of `mutex`, poisoned or not.
fn guard<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Events {
    fn sync(&self) -> std::sync::MutexGuard<'_, Watch<SyncStatus>> {
        self.sync
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn spaces(
        &self,
    ) -> std::sync::MutexGuard<'_, BTreeMap<SpaceId, Watch<SpaceStatus>>> {
        self.spaces
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn list(&self) -> std::sync::MutexGuard<'_, Option<Watch<Vec<SpaceInfo>>>> {
        self.list
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The messages since the last take, in order: the folds as one
    /// `folded` message (see below), then the sync status as `{"event":
    /// "sync", "status": status}` when it changed. None once the database
    /// closed.
    pub fn take(&self) -> Vec<Vec<u8>> {
        if self.feed.is_closed() {
            return Vec::new();
        }
        let version = self.data_version();
        let mut messages = Vec::new();
        messages.extend(self.folded());
        messages.extend(self.sync_message(version));
        if let Some(list) = self
            .list()
            .as_mut()
            .and_then(|watch| watch.take_at(version))
        {
            messages.push(cbor::encode(&entries([
                ("event", Value::Text("spaces".into())),
                ("spaces", space_list(&list)),
            ])));
        }
        if let Some(list) = guard(&self.account_spaces)
            .as_mut()
            .and_then(|watch| watch.take_at(version))
        {
            messages.push(cbor::encode(&entries([
                ("event", Value::Text("accountSpaces".into())),
                ("spaces", super::account::account_spaces(&list)),
            ])));
        }
        messages.extend(self.durability_and_view(version));
        messages.extend(self.pairing.take());
        messages.extend(self.files.take().iter().map(cbor::encode));
        messages.extend(self.file_jobs.take());
        for ask in self.asks.take(self.session) {
            messages.push(cbor::encode(&ask));
        }
        messages.extend(self.space_statuses(version));
        messages
    }

    /// The file's data version, read once for all the watches of one take
    /// or look (NOC-1105): each watch reads again only when it changed or
    /// a notify ran since its last read.
    fn data_version(&self) -> Option<i64> {
        self.sync().data_version()
    }

    /// The reports a page reads at once, as [`Events::take`] gives them
    /// when they changed: the sync status, the durability, the view and
    /// the status of each space the SDK follows. A host sends them between
    /// a call and its answer (NOC-1098), so that a page that reads
    /// `db.sync.current()` or `space.status.current()` when a write
    /// resolves already counts it. None once the database closed.
    pub fn take_reports(&self) -> Vec<Vec<u8>> {
        if self.feed.is_closed() {
            return Vec::new();
        }
        let version = self.data_version();
        let mut messages: Vec<Vec<u8>> = self.sync_message(version).into_iter().collect();
        messages.extend(self.durability_and_view(version));
        messages.extend(self.space_statuses(version));
        messages
    }

    /// The sync status as `{"event": "sync", "status": status}`, when it
    /// changed.
    fn sync_message(&self, version: Option<i64>) -> Option<Vec<u8>> {
        let status = self.sync().take_at(version)?;
        Some(cbor::encode(&entries([
            ("event", Value::Text("sync".into())),
            ("status", sync_status(&status)),
        ])))
    }

    /// The durability and the view's report, each when it changed.
    fn durability_and_view(&self, version: Option<i64>) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        if let Some(durability) = guard(&self.durability).take_at(version) {
            messages.push(cbor::encode(&entries([
                ("event", Value::Text("durability".into())),
                ("durability", super::reports::durability(&durability)),
            ])));
        }
        if let Some(view) = guard(&self.view).take_at(version) {
            messages.push(cbor::encode(&entries([
                ("event", Value::Text("view".into())),
                ("view", super::reports::view(&view)),
            ])));
        }
        messages
    }

    /// The status of each space the SDK follows whose status changed.
    fn space_statuses(&self, version: Option<i64>) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        for (space, watch) in self.spaces().iter_mut() {
            if let Some(status) = watch.take_at(version) {
                messages.push(cbor::encode(&entries([
                    ("event", Value::Text("spaceStatus".into())),
                    ("space", Value::Text(space.to_string())),
                    ("status", space_status(&status)),
                ])));
            }
        }
        messages
    }

    /// The folds since the last take as one message, `{"event": "folded",
    /// "folds": [{"space": id, "collections": [text], "changes":
    /// [{"collection": text, "ids": [id], "origin": "local" | "remote"}]}]}`;
    /// `None` when nothing folded.
    fn folded(&self) -> Option<Vec<u8>> {
        let folds = self.feed.take();
        if folds.is_empty() {
            return None;
        }
        let folds = folds
            .into_iter()
            .map(|fold| {
                let changes = fold
                    .changes
                    .into_iter()
                    .map(|changed| {
                        entries([
                            ("collection", Value::Text(changed.collection)),
                            (
                                "ids",
                                Value::Array(
                                    changed
                                        .ids
                                        .iter()
                                        .map(|id| Value::Text(id.to_string()))
                                        .collect(),
                                ),
                            ),
                            ("origin", Value::Text(changed.origin.name().into())),
                        ])
                    })
                    .collect();
                entries([
                    ("space", Value::Text(fold.space.to_string())),
                    (
                        "collections",
                        Value::Array(fold.collections.into_iter().map(Value::Text).collect()),
                    ),
                    ("changes", Value::Array(changes)),
                ])
            })
            .collect();
        Some(cbor::encode(&entries([
            ("event", Value::Text("folded".into())),
            ("folds", Value::Array(folds)),
        ])))
    }

    /// Resolves when a message waits to be taken, or the database closed.
    /// Another handle of the same file can record the relay's answers
    /// without waking this one, so the watches look again every
    /// [`LOOK_AGAIN`] (NOC-914).
    pub fn wait(&self) -> impl std::future::Future<Output = ()> + use<> {
        let events = self.clone();
        let mut timer = Box::pin(sleep(LOOK_AGAIN));
        std::future::poll_fn(move |cx| {
            if events.changed(cx) {
                return Poll::Ready(());
            }
            while timer.as_mut().poll(cx).is_ready() {
                timer.set(sleep(LOOK_AGAIN));
                // Every report is read again on the timer: a change that
                // no notify announced comes within this look (NOC-1105).
                events.forget_marks();
                if events.changed(cx) {
                    return Poll::Ready(());
                }
            }
            events.feed.poll_wait(cx)
        })
    }

    /// Makes every report's watch read again at the next look or take.
    fn forget_marks(&self) {
        self.sync().forget_mark();
        if let Some(watch) = self.list().as_mut() {
            watch.forget_mark();
        }
        if let Some(watch) = guard(&self.account_spaces).as_mut() {
            watch.forget_mark();
        }
        guard(&self.durability).forget_mark();
        guard(&self.view).forget_mark();
        for watch in self.spaces().values_mut() {
            watch.forget_mark();
        }
    }

    /// Whether a watch, an ask or pairing has a message to take; each
    /// wakes `cx` on its next change.
    fn changed(&self, cx: &mut Context<'_>) -> bool {
        let version = self.data_version();
        let waker = cx.waker();
        self.sync().changed_at(waker, version)
            || self
                .list()
                .as_mut()
                .is_some_and(|watch| watch.changed_at(waker, version))
            || guard(&self.account_spaces)
                .as_mut()
                .is_some_and(|watch| watch.changed_at(waker, version))
            || guard(&self.durability).changed_at(waker, version)
            || guard(&self.view).changed_at(waker, version)
            || self.asks.changed(self.session, cx)
            || self.pairing.changed(cx.waker())
            || self.files.changed(cx.waker())
            || self.file_jobs.changed(cx.waker())
            || self
                .spaces()
                .values_mut()
                .any(|watch| watch.changed_at(waker, version))
    }

    /// Whether the database these events follow is closed.
    pub fn is_closed(&self) -> bool {
        self.feed.is_closed()
    }

    /// Whether `other` follows the same database as these events.
    pub fn same(&self, other: &Events) -> bool {
        self.feed.same(&other.feed)
    }
}

/// The space list as `spaces.list` answers it and the `spaces` event
/// carries it: `[{"id": id, "role": text | null, "joining": bool,
/// "model": "ours" | "another" | null}]`, with `model` null while the
/// space is joining (RFC 0009, "Spaces").
pub(super) fn space_list(list: &[SpaceInfo]) -> Value {
    Value::Array(
        list.iter()
            .map(|info| {
                let role = info
                    .role
                    .map_or(Value::Null, |role| Value::Text(role_name(role).into()));
                let model = match info.model {
                    Some(SpaceModel::Ours) => Value::Text("ours".into()),
                    Some(SpaceModel::Another) => Value::Text("another".into()),
                    None => Value::Null,
                };
                entries([
                    ("id", Value::Text(info.id.to_string())),
                    ("role", role),
                    ("joining", Value::Bool(info.joining)),
                    ("model", model),
                ])
            })
            .collect(),
    )
}

/// A sync status as the bridge sends it (RFC 0009, "Sync and status").
pub(super) fn sync_status(status: &SyncStatus) -> Value {
    let connection = match status.connection {
        Connection::Connected => "connected",
        Connection::Connecting => "connecting",
        Connection::Offline => "offline",
        Connection::Paused => "paused",
        Connection::None => "none",
    };
    entries([
        ("connection", Value::Text(connection.into())),
        ("unconfirmed", Value::Unsigned(status.unconfirmed)),
        ("refused", Value::Unsigned(status.refused)),
        ("epochChanged", Value::Bool(status.epoch_changed)),
        (
            "error",
            status
                .error
                .as_ref()
                .map_or(Value::Null, |error| Value::Text(error.clone())),
        ),
    ])
}

/// A space's status as the bridge sends it (RFC 0009, "Sync and status"):
/// `{"role": "reader" | "writer" | "admin" | "removed",
/// "initialSyncComplete": bool, "behind": u64, "gaps": [id], "parked":
/// {reason: u64}, "newestModel": u64 | null, "rejected": {reason: u64},
/// "refused": [{"change": id, "code": text}], "lostGrants": [id],
/// "equivocations": [id], "exposed": bool, "waitingForKey": bool,
/// "badPersonKeyRecords": [fingerprint], "missingPersonKeys": u64,
/// "provisionalErasures":
/// [{"change": id, "age": milliseconds, "canUndo": bool, "performer":
/// member, "notice": {"code": text, "text": text}}], "onlyMember": bool}`.
/// A reason is its Rust name in lower camel case.
pub(super) fn space_status(status: &SpaceStatus) -> Value {
    let ids =
        |ids: &[ChangeId]| Value::Array(ids.iter().map(|id| Value::Text(id.to_string())).collect());
    let counts = |counts: Vec<(String, u64)>| {
        Value::Map(
            counts
                .into_iter()
                .map(|(reason, count)| (Key::Text(reason), Value::Unsigned(count)))
                .collect(),
        )
    };
    let role = status.role.map_or("removed", role_name);
    entries([
        ("role", Value::Text(role.into())),
        (
            "initialSyncComplete",
            Value::Bool(status.initial_sync_complete),
        ),
        ("behind", Value::Unsigned(status.behind)),
        ("gaps", ids(&status.gaps)),
        (
            "parked",
            counts(
                status
                    .parked
                    .iter()
                    .map(|(reason, count)| (lower_camel(&format!("{reason:?}")), *count))
                    .collect(),
            ),
        ),
        (
            "newestModel",
            status
                .newest_model
                .map_or(Value::Null, |version| Value::Unsigned(version.into())),
        ),
        (
            "rejected",
            counts(
                status
                    .rejected
                    .iter()
                    .map(|(reason, count)| (lower_camel(&format!("{reason:?}")), *count))
                    .collect(),
            ),
        ),
        (
            "refused",
            Value::Array(
                status
                    .refused
                    .iter()
                    .map(|refused| {
                        entries([
                            ("change", Value::Text(refused.change.to_string())),
                            ("code", Value::Text(refused.code.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("lostGrants", ids(&status.lost_grants)),
        ("equivocations", ids(&status.equivocations)),
        ("exposed", Value::Bool(status.exposed)),
        ("waitingForKey", Value::Bool(status.waiting_for_key)),
        (
            "badPersonKeyRecords",
            Value::Array(
                status
                    .bad_person_key_records
                    .iter()
                    .map(|fingerprint| Value::Text(fingerprint.to_string()))
                    .collect(),
            ),
        ),
        (
            "missingPersonKeys",
            Value::Unsigned(status.missing_person_keys.into()),
        ),
        (
            "provisionalErasures",
            Value::Array(
                status
                    .provisional_erasures
                    .iter()
                    .map(|erasure| {
                        entries([
                            ("change", Value::Text(erasure.change.to_string())),
                            (
                                "age",
                                Value::Unsigned(
                                    u64::try_from(erasure.age.as_millis()).unwrap_or(u64::MAX),
                                ),
                            ),
                            ("canUndo", Value::Bool(erasure.can_undo)),
                            // A member id's text form, 64 lowercase hex
                            // digits (Carsten, 2026-11-13, NOC-298).
                            ("performer", Value::Text(erasure.performer.to_string())),
                            (
                                "notice",
                                entries([
                                    (
                                        "code",
                                        Value::Text(lower_camel(&format!(
                                            "{:?}",
                                            erasure.notice.code
                                        ))),
                                    ),
                                    ("text", Value::Text(erasure.notice.text.into())),
                                ]),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("onlyMember", Value::Bool(status.only_member)),
        ("filesWaiting", Value::Unsigned(status.files_waiting)),
        ("fileQuota", Value::Bool(status.file_quota)),
    ])
}
