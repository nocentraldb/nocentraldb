//! The creating account and the author's account (RFC 0013, "Authors of
//! another account, until a dependency update"): until a dependency
//! update, the fold of a rich-text field takes operations only from
//! members of the account that created the space. The verdict reads only
//! the control state and a change's header (RFC 0008, "What the fold may
//! read"), so every member that holds the same control changes gives the
//! same one.

use std::collections::{BTreeMap, BTreeSet};

use super::certificate::Certificate;
use super::resolve::Resolved;
use crate::change::HeaderFields;
use crate::ids::MemberId;

/// Whether the certificates `a` and `b` name one account: the same account
/// key (key 1), or each carries an account key statement (key 6) that
/// verifies under its recovery key and names its own certificate's account
/// key, and the two statements name the same recovery key (RFC 0010, "The
/// account's identity"). It can fail to recognise one account, never join
/// two: only the recovery key signs a statement that ties an account key
/// to it. A linked per-database account's certificate names another
/// account key and no statement of the recovery key, so it is another
/// account.
pub fn one_account(a: &Certificate, b: &Certificate) -> bool {
    if a.account_key == b.account_key {
        return true;
    }
    let recovery = |certificate: &Certificate| {
        certificate
            .statement
            .as_ref()
            .filter(|s| s.account_key == certificate.account_key && s.verify())
            .map(|s| s.recovery_key)
    };
    matches!((recovery(a), recovery(b)), (Some(a), Some(b)) if a == b)
}

/// For each member, the from generation of each of its admissions and
/// whether it names another account than the creating one.
pub(crate) type AdmissionVerdicts = BTreeMap<MemberId, Vec<(u64, bool)>>;

impl Resolved {
    /// The certificate of the space's genesis: the creating account's.
    fn creating_certificate(&self) -> Option<&Certificate> {
        let genesis = self.genesis?;
        self.members.1.values().find_map(|admissions| {
            admissions
                .iter()
                .find(|admission| admission.change == genesis)
                .map(|admission| &admission.certificate)
        })
    }

    /// The certificate `author` writes under at `generation`: that of the
    /// last accepted genesis or add of the author, in the order, whose
    /// from generation is `generation` or one it descends from; else the
    /// author's last certificate, for a change no entry admits, such as a
    /// rejected one.
    fn certificate_at(&self, author: MemberId, generation: u64) -> Option<&Certificate> {
        let state = self.members.0.get(&author)?;
        let admitting = self
            .members
            .1
            .get(&author)
            .into_iter()
            .flatten()
            .rev()
            .find(|admission| self.descends(generation, admission.from_generation));
        Some(admitting.map_or(&state.certificate, |admission| &admission.certificate))
    }

    /// Whether the author of a sealed change with these header fields
    /// belongs to another account than the space's creating account: then
    /// the fold parks its rich-text updates until a dependency update
    /// (RFC 0013, "Authors of another account, until a dependency
    /// update"). An author or genesis the state does not hold counts as
    /// another account.
    pub fn other_account(&self, header: impl Into<HeaderFields>) -> bool {
        let header = header.into();
        match (
            self.creating_certificate(),
            self.certificate_at(header.author, header.key_generation),
        ) {
            (Some(creating), Some(author)) => !one_account(creating, author),
            _ => true,
        }
    }

    /// Whether `member` writes as another account than the space's
    /// creating account at the current generation: the SDK refuses its
    /// rich-text writes (RFC 0013, "A member of another account").
    pub fn writes_as_other_account(&self, member: MemberId) -> bool {
        let Some(generation) = self.current_generation() else {
            return true;
        };
        match (
            self.creating_certificate(),
            self.certificate_at(member, generation),
        ) {
            (Some(creating), Some(own)) => !one_account(creating, own),
            _ => true,
        }
    }

    /// For each member, its admissions and whether each names another
    /// account than the creating one: what the verdict of its changes
    /// reads, beside the generation graph.
    pub(crate) fn admission_verdicts(&self) -> AdmissionVerdicts {
        let creating = self.creating_certificate();
        self.members
            .1
            .iter()
            .map(|(member, admissions)| {
                let verdicts = admissions
                    .iter()
                    .map(|admission| {
                        let other =
                            creating.is_none_or(|c| !one_account(c, &admission.certificate));
                        (admission.from_generation, other)
                    })
                    .collect();
                (*member, verdicts)
            })
            .collect()
    }
}

/// The members whose changes' verdict may differ between the admission
/// verdicts `before` and `after`: their admissions changed, or, when the
/// generation graph changed (`graph`), they hold admissions of both
/// accounts, whose cover moves with the graph.
pub(crate) fn changed(
    before: &AdmissionVerdicts,
    after: &AdmissionVerdicts,
    graph: bool,
) -> BTreeSet<MemberId> {
    let mixed = |verdicts: &Vec<(u64, bool)>| {
        verdicts.iter().any(|(_, other)| *other) && verdicts.iter().any(|(_, other)| !*other)
    };
    after
        .iter()
        .filter(|(member, verdicts)| {
            before.get(*member) != Some(*verdicts) || (graph && mixed(verdicts))
        })
        .map(|(member, _)| *member)
        .collect()
}
