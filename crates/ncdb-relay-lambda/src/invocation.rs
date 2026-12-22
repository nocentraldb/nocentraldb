//! What one invocation of the function is, and where it goes (NOC-290).
//!
//! The function has three callers:
//!
//! - **API Gateway**, with a WebSocket event per route. It goes to the
//!   [`Handler`].
//! - **The daily schedule** (`infra/aws`), whose event is exactly
//!   [`SWEEP_INPUT`]. It runs the orphan sweep over frames last written more
//!   than [`SWEEP_AGE`] ago (RFC 0007, "How large changes go to S3"), so it
//!   never deletes the frame of an append still in flight.
//! - **The operator**, whose event is exactly [`INDEX_INPUT`]. It runs one
//!   bounded run of the backfill of the control-only index and its control
//!   numbers (NOC-660, NOC-833 Q1), and the operator invokes it again until
//!   its end line says the backfill is done (`docs/relay-deploy.md`).
//!   Its event [`END_RESTORE_INPUT`], with at most an `"after"`, ends a
//!   restore of the relay in bounded runs (NOC-890; `end_restore.rs`).
//!
//! A WebSocket event never reaches the sweep or the backfill: API
//! Gateway's events always carry `requestContext`, and a member's message
//! is only ever their `body`. Anything that is none of these is refused.

use std::future::Future;
use std::time::{Duration, Instant};

use aws_lambda_events::apigw::ApiGatewayWebsocketProxyRequest;
use ncdb_relay::store::StoreError;
use ncdb_relay::store::file::FileStore;
use ncdb_relay::store::pairing::PairingStore;
use serde_json::Value;

use crate::connections::{ConnectionApi, Connections};
use crate::event::Event;
use crate::handler::{FileUrls, Handler, Urls};

mod end_restore;

/// The schedule's event, which the stack sets as its input.
pub const SWEEP_INPUT: &str = r#"{"ncdb-relay":"sweep-orphans"}"#;

/// The operator's event, which runs one bounded run of the backfill of the
/// control-only index and its control numbers (NOC-660, NOC-833 Q1).
pub const INDEX_INPUT: &str = r#"{"ncdb-relay":"index-controls"}"#;

/// The operator's event that ends a restore (RFC 0007, "Restores and the
/// relay epoch"; NOC-890, NOC-1006). A run that stops before the end names
/// the space it stopped after, and the operator continues with this event
/// and that `"after"`.
pub const END_RESTORE_INPUT: &str = r#"{"ncdb-relay":"end-restore"}"#;

/// How old an orphan frame must be before the sweep deletes it: a day, in
/// milliseconds.
pub const SWEEP_AGE: u64 = 24 * 60 * 60 * 1000;

/// How long before the invocation's deadline the sweep and the backfill
/// stop (NOC-293): a run that stops in time logs its end and stores where
/// it got to, which a run Lambda's timeout cuts off would not.
pub const SWEEP_MARGIN: Duration = Duration::from_secs(5);

/// How a sweep's run left its pass (NOC-293).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The run stopped before the deadline; the next continues the pass.
    Paused,
    /// The run reached the end of the frames: the pass is complete.
    Completed,
    /// A pass completed less than a day ago: the run did nothing.
    Skipped,
}

impl Pass {
    /// The pass as the log names it.
    pub fn name(self) -> &'static str {
        match self {
            Pass::Paused => "paused",
            Pass::Completed => "completed",
            Pass::Skipped => "skipped",
        }
    }
}

/// What one run of the sweep did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swept {
    /// The orphans it deleted.
    pub deleted: u32,
    /// How it left its pass.
    pub pass: Pass,
}

/// How a run of the backfill left it (NOC-660).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backfill {
    /// The run stopped before the deadline; the next continues it.
    Paused,
    /// The run reached the end of the spaces: every space is numbered,
    /// and the backfill is done.
    Completed,
    /// The backfill was done before: the run did nothing.
    Done,
    /// The log has no control-only index yet: the run did nothing.
    NoIndex,
    /// DynamoDB is still building the index: the run did nothing.
    NotReady,
}

impl Backfill {
    /// The backfill as the log names it.
    pub fn name(self) -> &'static str {
        match self {
            Backfill::Paused => "paused",
            Backfill::Completed => "completed",
            Backfill::Done => "done",
            Backfill::NoIndex => "no-index",
            Backfill::NotReady => "not-ready",
        }
    }
}

/// What one run of the backfill did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indexed {
    /// The control items it looked at.
    pub visited: u32,
    /// The control items it gave their index entry and number.
    pub indexed: u32,
    /// How it left the backfill.
    pub backfill: Backfill,
}

/// The backend's work in bounded runs, outside the WebSocket API: the
/// orphan sweep and the backfill of the control-only index, as the AWS
/// backend runs them (`ncdb_relay_aws::AwsStore::sweep_orphans_run` and
/// `index_controls_run`).
pub trait Sweep: Send + Sync {
    /// One run at `now`, in milliseconds since the Unix epoch: it deletes
    /// orphan frames last written before `cutoff`, continuing where the
    /// last run stopped, until `deadline`.
    fn sweep(
        &self,
        cutoff: u64,
        now: u64,
        deadline: Instant,
    ) -> impl Future<Output = Result<Swept, StoreError>> + Send;

    /// One run of the backfill of the control-only index, continuing where
    /// the last run stopped, until `deadline`.
    fn index_controls(
        &self,
        deadline: Instant,
    ) -> impl Future<Output = Result<Indexed, StoreError>> + Send;
}

/// One invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invocation {
    /// A WebSocket event of API Gateway.
    WebSocket(Event),
    /// The daily schedule's event.
    SweepOrphans,
    /// The operator's event, for the backfill of the control-only index.
    IndexControls,
    /// The operator's event that ends a restore, continuing after a space.
    EndRestore(Option<ncdb_core::ids::SpaceId>),
}

/// Why an invocation's event is neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not an event of API Gateway's WebSocket API, the schedule's or the
    /// operator's.
    Unknown,
    /// An event of the WebSocket API that does not read as one.
    NotAnEvent(crate::event::NotAnEvent),
}

impl Invocation {
    /// Reads the event Lambda hands the function.
    pub fn read(payload: Value) -> Result<Invocation, Refused> {
        let sweep: Value = serde_json::from_str(SWEEP_INPUT).map_err(|_| Refused::Unknown)?;
        if payload == sweep {
            return Ok(Invocation::SweepOrphans);
        }
        let index: Value = serde_json::from_str(INDEX_INPUT).map_err(|_| Refused::Unknown)?;
        if payload == index {
            return Ok(Invocation::IndexControls);
        }
        if let Some(after) = end_restore::read(&payload) {
            return Ok(Invocation::EndRestore(after));
        }
        if !payload.get("requestContext").is_some_and(Value::is_object) {
            return Err(Refused::Unknown);
        }
        let request: ApiGatewayWebsocketProxyRequest =
            serde_json::from_value(payload).map_err(|_| Refused::Unknown)?;
        Event::from_request(&request)
            .map(Invocation::WebSocket)
            .map_err(Refused::NotAnEvent)
    }
}

/// Handles one invocation at `now`, in milliseconds since the Unix epoch,
/// writes its log lines through `log`, and returns whether it failed. Only
/// a failed sweep or backfill fails; the WebSocket API is always answered.
///
/// A sweep writes two lines, `{"sweep":"orphans","phase":"start",…}` before
/// it runs and `…"phase":"end"…` after, so a run Lambda's timeout cut off
/// shows as a start without an end, which the stack's alarm counts. A run
/// of the backfill writes `{"index":"controls","phase":"start",…}` and
/// `…"phase":"end"…` the same way; its end line names how the backfill
/// stands, as `"backfill"`.
pub async fn invoke<S, C, A, U, W>(
    handler: &Handler<S, C, A, U>,
    sweep: &W,
    payload: Value,
    now: u64,
    deadline: Instant,
    log: &(dyn Fn(&str) + Sync),
) -> bool
where
    S: PairingStore + FileStore,
    C: Connections,
    A: ConnectionApi,
    U: Urls<S> + FileUrls<S>,
    W: Sweep,
{
    match Invocation::read(payload) {
        Ok(Invocation::WebSocket(event)) => {
            log(&handler.handle(event).await.to_string());
            false
        }
        Ok(Invocation::SweepOrphans) => {
            let started = Instant::now();
            let cutoff = now.saturating_sub(SWEEP_AGE);
            log(&format!(
                "{{\"sweep\":\"orphans\",\"phase\":\"start\",\"cutoff\":{cutoff},\"at\":{now}}}"
            ));
            let result = sweep
                .sweep(
                    cutoff,
                    now,
                    deadline.checked_sub(SWEEP_MARGIN).unwrap_or(deadline),
                )
                .await;
            let ms = started.elapsed().as_millis();
            // A store error's text can name the bucket and keys; the line
            // keeps only that it failed.
            let (detail, failed) = match result {
                Ok(swept) => (
                    format!(
                        "\"deleted\":{},\"pass\":\"{}\"",
                        swept.deleted,
                        swept.pass.name()
                    ),
                    false,
                ),
                Err(_) => (String::from("\"failed\":true"), true),
            };
            log(&format!(
                "{{\"sweep\":\"orphans\",\"phase\":\"end\",\"cutoff\":{cutoff},{detail},\"at\":{now},\"ms\":{ms}}}"
            ));
            failed
        }
        Ok(Invocation::IndexControls) => index_controls(sweep, now, deadline, log).await,
        Ok(Invocation::EndRestore(after)) => {
            end_restore::run(handler.relay(), after, now, deadline, log).await
        }
        Err(refused) => {
            log(&format!("{{\"refused\":\"{refused:?}\"}}"));
            false
        }
    }
}

/// One run of the backfill, with its two log lines; whether it failed.
async fn index_controls<W: Sweep>(
    sweep: &W,
    now: u64,
    deadline: Instant,
    log: &(dyn Fn(&str) + Sync),
) -> bool {
    let started = Instant::now();
    log(&format!(
        "{{\"index\":\"controls\",\"phase\":\"start\",\"at\":{now}}}"
    ));
    let result = sweep
        .index_controls(deadline.checked_sub(SWEEP_MARGIN).unwrap_or(deadline))
        .await;
    let ms = started.elapsed().as_millis();
    // A store error's text can name the tables; the line keeps only that
    // it failed.
    let (detail, failed) = match result {
        Ok(run) => (
            format!(
                "\"visited\":{},\"indexed\":{},\"backfill\":\"{}\"",
                run.visited,
                run.indexed,
                run.backfill.name()
            ),
            false,
        ),
        Err(_) => (String::from("\"failed\":true"), true),
    };
    log(&format!(
        "{{\"index\":\"controls\",\"phase\":\"end\",{detail},\"at\":{now},\"ms\":{ms}}}"
    ));
    failed
}

#[cfg(feature = "aws")]
impl Sweep for ncdb_relay_aws::AwsStore {
    async fn sweep(&self, cutoff: u64, now: u64, deadline: Instant) -> Result<Swept, StoreError> {
        use ncdb_relay_aws::{SweepBudget, SweepOutcome};
        let run = self
            .sweep_orphans_run(cutoff, now, SweepBudget::until(deadline))
            .await?;
        let pass = match run.outcome {
            SweepOutcome::Paused => Pass::Paused,
            SweepOutcome::Completed => Pass::Completed,
            SweepOutcome::Skipped => Pass::Skipped,
        };
        Ok(Swept {
            deleted: run.deleted,
            pass,
        })
    }

    async fn index_controls(&self, deadline: Instant) -> Result<Indexed, StoreError> {
        use ncdb_relay_aws::{IndexOutcome, SweepBudget};
        let run = self
            .index_controls_run(SweepBudget::until(deadline))
            .await?;
        let backfill = match run.outcome {
            IndexOutcome::Paused => Backfill::Paused,
            IndexOutcome::Completed => Backfill::Completed,
            IndexOutcome::Done => Backfill::Done,
            IndexOutcome::NoIndex => Backfill::NoIndex,
            IndexOutcome::NotReady => Backfill::NotReady,
        };
        Ok(Indexed {
            visited: run.visited,
            indexed: run.indexed,
            backfill,
        })
    }
}
