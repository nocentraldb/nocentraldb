//! The order in which the page gets a call's answer and the events around
//! it (NOC-1102, NOC-1098): the events that waited when the call came,
//! then the reports the call changed, then its answer, then the other
//! events that came while it ran.

use super::{Bridge, Events};

/// The calls that change no report the page reads at once (the sync
/// status, the durability, the view's report, a space's status), or whose
/// answer is such a report itself. Every other call, a new one included,
/// sends the reports it changed before its answer (NOC-1098). The calls
/// whose answer is a report keep them after it: a report taken between the
/// call's own read and its answer is newer than the answer, and the page
/// would keep the older one.
pub(super) const READS: &[&str] = &[
    // Their answer is a report, or holds one.
    "open",
    "space.status",
    "durability",
    "view",
    // Reads.
    "find",
    "get",
    "spaces.get",
    "spaces.list",
    "spaces.follow",
    "members.list",
    "invitation",
    "sync.isConfirmed",
    "space.version",
    "space.compare",
    "space.sourceOf",
    "space.copyOf",
    "references.throughTraces",
    "references.follow",
    "erasures.list",
    "account.spaces",
    "account.followSpaces",
    "account.fingerprint",
    "account.fingerprintWordsMatch",
    "account.pairingFingerprint",
    "account.pairingFingerprintWords",
    "richText.read",
];

/// Whether `call` may change a report the page reads at once, so that its
/// answer waits for those reports: every call but the [`READS`].
pub(super) fn may_change_reports(call: &str) -> bool {
    !READS.contains(&call)
}

/// A call's answer, and whether the call may change a report the page
/// reads at once.
pub struct Answered {
    /// The answer, as [`Bridge::handle`] gives it.
    pub bytes: Vec<u8>,
    /// Whether the call may change a report: a host sends
    /// [`Events::take_reports`] before the answer when it does.
    pub may_change_reports: bool,
}

impl Answered {
    /// The answer of a call that changes no report.
    pub(super) fn reading(bytes: Vec<u8>) -> Answered {
        Answered {
            bytes,
            may_change_reports: false,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// What runs once between the next call and the reports
    /// `handle_in_order` sends after it: a test changes a report there.
    pub(super) static BETWEEN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

impl Bridge {
    /// Answers one request as [`Bridge::handle`] does, with the events of
    /// the open database around it, in the order the page is to get them:
    /// the events that waited when the call came (NOC-1102), then, for a
    /// call that may change one, the reports it changed
    /// ([`Events::take_reports`]; NOC-1098), then its answer, then the
    /// other events that came while it ran. So a change folded before the
    /// call reaches the page before an answer that knows it, a write
    /// resolves with the counts that hold it, and the events a call
    /// causes, such as a new subscription's first one, come after the
    /// answer that names it. A change folded while the call runs comes
    /// after its answer, which may know it already.
    pub async fn handle_in_order(&mut self, request: &[u8]) -> Vec<Vec<u8>> {
        let mut out = self.events.as_ref().map(Events::take).unwrap_or_default();
        let answered = self.answer(request).await;
        #[cfg(test)]
        if let Some(between) = BETWEEN.with(|between| between.borrow_mut().take()) {
            between();
        }
        if answered.may_change_reports
            && let Some(events) = &self.events
        {
            out.extend(events.take_reports());
        }
        out.push(answered.bytes);
        if let Some(events) = &self.events {
            out.extend(events.take());
        }
        out
    }
}
