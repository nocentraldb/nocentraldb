//! Admission on the way up (RFC 0015, "In the SDK"): when the relay
//! refuses a push whose first change is a genesis with `not_allowed`, and
//! the app passed an admission function, the session calls it with the
//! account's identity, presents the answer with `admit`, and pushes the
//! same frames again, once (pm, 2026-11-23, NOC-469).
//!
//! Whatever goes wrong on the way leaves the genesis refused, and its
//! refusal names why, so the app learns it from the space's status
//! (NOC-984): [`FAILED`] when the app's function failed, [`INVALID`] when
//! its text is no admission, [`REFUSED`] when the relay did not take the
//! admission. Any other error of `admit`, such as `unavailable`, leaves
//! `not_allowed`. Without a function, or while the account has no identity,
//! the refusal stays `not_allowed`, and so does the relay's answer to the
//! genesis pushed again after an admission it took.
//!
//! Only `not_allowed` on a push's first result starts it: the relay sends
//! that code only for a genesis it does not admit (RFC 0007, "Who may
//! create a space").

use ncdb_core::admission::Admission;
use ncdb_core::ids::SpaceId;

use super::super::transport::Transport;
use super::super::wire::{self, Answer, Pushed};
use super::{End, Session, with};

/// The app's admission function failed, or gave no text.
pub(crate) const FAILED: &str = "admission_failed";
/// The function's text is not an admission.
pub(crate) const INVALID: &str = "admission_invalid";
/// The relay did not take the admission: it answered `admit` with
/// `not_allowed` or `malformed`.
pub(crate) const REFUSED: &str = "admission_refused";
/// The reasons the SDK records for a genesis it could not get admitted.
pub(crate) const REASONS: [&str; 3] = [FAILED, INVALID, REFUSED];

/// The results of a push, and why the admission of its genesis failed, if
/// the session tried one and it did.
pub(super) struct Admitted {
    pub(super) results: Vec<Pushed>,
    pub(super) failed: Option<&'static str>,
}

impl Admitted {
    fn failed(results: Vec<Pushed>, reason: &'static str) -> Self {
        Admitted {
            results,
            failed: Some(reason),
        }
    }
}

impl From<Vec<Pushed>> for Admitted {
    fn from(results: Vec<Pushed>) -> Self {
        Admitted {
            results,
            failed: None,
        }
    }
}

impl<T: Transport> Session<'_, T> {
    /// The results of the push of `frames` to `space`: `results`, or, when
    /// they refuse a genesis and an admission admits it, those of the push
    /// again.
    pub(super) async fn admitted(
        &mut self,
        space: SpaceId,
        frames: &[Vec<u8>],
        results: Vec<Pushed>,
    ) -> Result<Admitted, End> {
        let refused =
            matches!(results.first(), Some(Pushed::Rejected(code)) if code == "not_allowed");
        // A genesis is small: a frame that went through an upload is none.
        if !refused || !frames.iter().all(|frame| wire::fits_a_push(frame)) {
            return Ok(results.into());
        }
        let (fetch, identity) = with(self.db, |inner| {
            (inner.admission.clone(), crate::admission::identity(inner))
        })?;
        let (Some(fetch), Some(identity)) = (fetch, identity) else {
            return Ok(results.into());
        };
        let Some(text) = fetch(identity).await else {
            return Ok(Admitted::failed(results, FAILED));
        };
        let Ok(admission) = text.trim().parse::<Admission>() else {
            return Ok(Admitted::failed(results, INVALID));
        };
        let req = self.req();
        self.send(wire::admit(req, admission.encode())).await?;
        match self.ask(req).await? {
            // The relay does not take the admission (RFC 0007, "Admit").
            Answer::Error { code, .. } if code == "not_allowed" || code == "malformed" => {
                return Ok(Admitted::failed(results, REFUSED));
            }
            Answer::Error { .. } => return Ok(results.into()),
            Answer::Other { .. } => {}
            answer => {
                self.answer(space, answer)?;
                return Ok(results.into());
            }
        }
        let req = self.req();
        self.send(wire::push(req, space, frames)).await?;
        match self.ask(req).await? {
            Answer::Pushed { results, .. } => Ok(results.into()),
            answer => {
                self.answer(space, answer)?;
                Ok(results.into())
            }
        }
    }
}
