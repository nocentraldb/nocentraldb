//! Why a pairing request or wait is no longer open, as every
//! `PairingExpired` gives it in its reason (Carsten, 2026-12-23, NOC-1035;
//! RFC 0019, "In the protocol"). The new device knows whether it withdrew
//! its own request; the account's devices keep the reason the relay's
//! `pairing-closed` gave for each request they were shown, a few at a
//! time, until they stop following or follow anew. A request declined or challenged by
//! another device of the account counts as answered, one the new device
//! replaced with another request or a wait as replaced (owner, 2026-12-28, NOC-1049), and one
//! whose end the device does not know as lapsed (pm, 2026-12-23).

use std::collections::VecDeque;

use crate::db::Inner;
use crate::error::{Error, ErrorCode};

/// How many reasons of closed requests an account's device keeps: the
/// oldest goes when another comes, so nothing grows.
const KEPT: usize = 16;

/// Why a request or wait is no longer open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    /// It lapsed after 10 minutes, or its end is not known.
    Lapsed,
    /// The new device withdrew it.
    Withdrawn,
    /// A device of the account answered, declined or challenged it.
    Answered,
    /// The scanned device waits for no answer from this account.
    NotWaiting,
    /// The new device posted another request, which took its place.
    Replaced,
}

impl Closed {
    /// The reason as the error gives it.
    fn name(self) -> &'static str {
        match self {
            Closed::Lapsed => "lapsed",
            Closed::Withdrawn => "withdrawn",
            Closed::Answered => "answered",
            Closed::NotWaiting => "notWaiting",
            Closed::Replaced => "replaced",
        }
    }

    /// The `PairingExpired` with this reason and its text.
    pub(crate) fn error(self) -> Error {
        let text = match self {
            Closed::Lapsed => crate::texts::error::PAIRING_LAPSED,
            Closed::Withdrawn => crate::texts::error::PAIRING_WITHDRAWN,
            Closed::Answered => crate::texts::error::PAIRING_ANSWERED,
            Closed::NotWaiting => crate::texts::error::PAIRING_NOT_WAITING,
            Closed::Replaced => crate::texts::error::PAIRING_REPLACED,
        };
        Error::new(ErrorCode::PairingExpired, text).with_reason(self.name())
    }

    /// The reason a relay's `pairing-closed` gives, as the SDK reports it.
    fn of_relay(reason: &str) -> Closed {
        match reason {
            "withdrawn" => Closed::Withdrawn,
            "replaced" => Closed::Replaced,
            "answered" | "declined" | "challenged" => Closed::Answered,
            _ => Closed::Lapsed,
        }
    }
}

/// The reasons an account's device keeps for the requests that closed.
#[derive(Default)]
pub(crate) struct Reasons(VecDeque<([u8; 16], Closed)>);

impl Reasons {
    /// Keeps why the request `id` closed, as the relay gave it.
    pub(crate) fn keep(&mut self, id: [u8; 16], reason: &str) {
        self.0.retain(|(kept, _)| *kept != id);
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((id, Closed::of_relay(reason)));
    }

    /// Forgets them all, as the device stops following the mailbox or
    /// follows it anew.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    fn of(&self, id: [u8; 16]) -> Closed {
        self.0
            .iter()
            .find(|(kept, _)| *kept == id)
            .map_or(Closed::Lapsed, |(_, reason)| *reason)
    }
}

/// The `PairingExpired` of the request `id` this account's device was
/// shown: with the reason the relay gave when it closed, else lapsed.
pub(crate) fn ended(inner: &mut Inner, id: [u8; 16]) -> Error {
    let reason = inner
        .sync
        .as_ref()
        .map_or(Closed::Lapsed, |sync| sync.mailbox.closed.of(id));
    reason.error()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_reason_maps_to_one_of_the_four() {
        let mut reasons = Reasons::default();
        for (id, reason) in [
            (1, "lapsed"),
            (2, "withdrawn"),
            (3, "answered"),
            (4, "declined"),
            (5, "challenged"),
            (6, "something new"),
        ] {
            reasons.keep([id; 16], reason);
        }
        let named = |id| reasons.of([id; 16]).name();
        assert_eq!(
            [1, 2, 3, 4, 5, 6, 7].map(named),
            [
                "lapsed",
                "withdrawn",
                "answered",
                "answered",
                "answered",
                "lapsed",
                "lapsed"
            ]
        );
    }

    #[test]
    fn a_relay_s_replaced_is_a_pairing_expired_replaced() {
        let mut reasons = Reasons::default();
        reasons.keep([1; 16], "replaced");
        let error = reasons.of([1; 16]).error();
        assert_eq!(error.code(), ErrorCode::PairingExpired);
        assert_eq!(error.reason(), Some("replaced"));
    }

    #[test]
    fn only_the_last_few_reasons_are_kept() {
        let mut reasons = Reasons::default();
        for id in 0..=KEPT as u8 {
            reasons.keep([id; 16], "withdrawn");
        }
        assert_eq!(reasons.0.len(), KEPT);
        assert_eq!(reasons.of([0; 16]), Closed::Lapsed, "the oldest went");
        assert_eq!(reasons.of([KEPT as u8; 16]), Closed::Withdrawn);
        reasons.clear();
        assert_eq!(reasons.of([KEPT as u8; 16]), Closed::Lapsed);
    }

    #[test]
    fn each_reason_is_a_pairing_expired_with_its_name() {
        for reason in [
            Closed::Lapsed,
            Closed::Withdrawn,
            Closed::Answered,
            Closed::NotWaiting,
            Closed::Replaced,
        ] {
            let error = reason.error();
            assert_eq!(error.code(), ErrorCode::PairingExpired);
            assert_eq!(error.reason(), Some(reason.name()));
        }
    }
}
