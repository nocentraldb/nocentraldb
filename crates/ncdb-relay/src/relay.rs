//! The relay core (RFC 0007, "What the relay checks"): every check a
//! received change goes through before a backend appends it.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use ncdb_core::change::{Change, Kind};
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_core::membership::{
    self, AccountKeyStatement, Action, BodyError, Certificate, ControlBody, Entry, Rejection,
    Verdict,
};
use ncdb_core::seal;

use crate::error::ErrorCode;
use crate::known::{Known, Memory};
use crate::large::PushFrame;
use crate::record;
use crate::store::{
    AppendOutcome, Effect, Entry as LogEntry, Epoch, NewEntry, Position, RelayStore, StoreError,
};

/// How often the core re-checks and retries an append, or a put of
/// person-key records, that another one overtook before it answers
/// `unavailable`.
pub(crate) const RETRIES: usize = 64;

/// How many entries the core reads at once when it collects a space's
/// control changes.
pub(crate) const PAGE: u32 = 1024;

/// The most frame bytes one read of the whole log loads, unless one frame
/// alone is larger: 4 MiB. A space of large changes costs the relay at most
/// this much memory per read, not a page of 16 MiB frames.
pub const PAGE_BYTES: u64 = 4 * 1024 * 1024;

/// The largest frame the relay accepts: 16 MiB (RFC 0007, "Large changes").
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// How long after accepting a provisional shred the relay first accepts an
/// erasure decision that finalizes it: 7 days, in the clock's milliseconds
/// (RFC 0007, "What the relay checks"; Carsten, 2026-11-11, NOC-230).
pub const FINALIZE_AFTER: u64 = 7 * 24 * 60 * 60 * 1000;

/// What a relay deployment configures.
#[derive(Clone, Debug)]
pub struct Config {
    /// The accounts whose members may create spaces on this relay, by
    /// their identity: the recovery key, or the account key of an account
    /// without one (RFC 0007, "What the relay checks", who may create a
    /// space; RFC 0015, "The account's identity"). An entry that holds an
    /// account key also matches a certificate of that key whose statement
    /// names a recovery key, until the account's first recovery.
    pub allowed_accounts: BTreeSet<[u8; 32]>,
    /// The public admission keys whose admissions the relay takes, one per
    /// app (RFC 0015, "Admission tokens"; `NCDB_ADMISSION_KEYS`). Empty, it
    /// takes none.
    pub admission_keys: BTreeSet<[u8; 32]>,
    /// The largest frame the relay accepts.
    pub max_frame: usize,
    /// The operator's limit of stored file bytes per identity, for an
    /// identity whose admission names none (RFC 0015, "Stored file bytes";
    /// `NCDB_FILE_BYTES`). None: no limit.
    pub file_bytes: Option<u64>,
    /// The relay's clock, in milliseconds since the Unix epoch.
    pub clock: fn() -> u64,
}

impl Config {
    /// A configuration that lets members of these accounts create spaces.
    pub fn new(allowed_accounts: BTreeSet<[u8; 32]>) -> Config {
        Config {
            allowed_accounts,
            admission_keys: BTreeSet::new(),
            max_frame: MAX_FRAME,
            file_bytes: None,
            clock: now,
        }
    }
}

/// The identity of the account that issued `certificate` (RFC 0015, "The
/// account's identity"): the recovery key its account key statement names,
/// which survives a recovery and a lost device; the account key for an
/// account without a statement.
pub(crate) fn identity(certificate: &Certificate) -> [u8; 32] {
    certificate
        .statement
        .as_ref()
        .map_or(certificate.account_key, |statement| statement.recovery_key)
}

/// How a statement's number stands against the highest the relay has seen
/// for its identity.
enum Standing {
    /// A higher number is stored: an account key replaced this one.
    Superseded,
    /// The stored number is this one, or the entry brings no statement.
    Seen,
    /// No higher number is stored: the effect raises it to this one.
    New(Effect),
}

impl Standing {
    /// The effect that raises the stored number, if any.
    fn effect(self) -> Option<Effect> {
        match self {
            Standing::New(effect) => Some(effect),
            Standing::Superseded | Standing::Seen => None,
        }
    }
}

/// The account key statement a control entry brings: the one in the
/// certificate of an add, or of an account key statement entry.
fn statement_in(entry: &Entry) -> Option<&AccountKeyStatement> {
    match entry {
        Entry::Membership(membership) => match &membership.action {
            Action::Add { certificate, .. } => certificate.statement.as_deref(),
            _ => None,
        },
        Entry::AccountKeyStatement(statement) => Some(statement),
        _ => None,
    }
}

/// The system clock in milliseconds since the Unix epoch.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl From<StoreError> for ErrorCode {
    /// A backend that failed appended nothing.
    fn from(_: StoreError) -> ErrorCode {
        ErrorCode::Unavailable
    }
}

/// The result of one frame of a push.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pushed {
    /// Appended at this position.
    Accepted(Position),
    /// The relay already holds this change id, at this position.
    Duplicate(Position),
    /// Refused, with this code.
    Rejected(ErrorCode),
}

/// The results of a push, and the members its appends made current.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Push {
    /// One result per frame, in the order of the frames.
    pub results: Vec<Pushed>,
    /// The members that an accepted control change made current in the
    /// space, each once, in the order they became current: the relay tells
    /// their open connections with `added` (RFC 0007, "Subscribe").
    pub added: Vec<MemberId>,
}

/// A page of a space's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pulled {
    /// The entries after the cursor, in position order.
    pub entries: Vec<LogEntry>,
    /// The space's head.
    pub head: Position,
}

/// The relay core over a backend.
#[derive(Debug)]
pub struct Relay<S> {
    store: S,
    config: Config,
    memory: Memory,
}

impl<S: RelayStore> Relay<S> {
    /// The relay core over `store`.
    pub fn new(store: S, config: Config) -> Relay<S> {
        Relay {
            store,
            config,
            memory: Memory::default(),
        }
    }

    /// The backend.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// What the relay remembers of the spaces between requests.
    pub(crate) fn memory(&self) -> &Memory {
        &self.memory
    }

    /// The deployment's configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The entries of `space` after the cursor `after`, at most `limit` and
    /// at most [`PAGE_BYTES`] of frames (at least one entry, when there is
    /// one), for `reader`.
    pub async fn pull(
        &self,
        reader: MemberId,
        space: SpaceId,
        epoch: Epoch,
        after: Position,
        limit: u32,
    ) -> Result<Pulled, ErrorCode> {
        if self.store.epoch().await? != epoch {
            return Err(ErrorCode::EpochChanged);
        }
        let Some(head) = self.store.head(space).await? else {
            return Err(ErrorCode::UnknownSpace);
        };
        self.check_uploader(reader, space).await?;
        if after > head {
            return Err(ErrorCode::BadCursor);
        }
        let entries = self
            .store
            .read_bounded(space, after, limit, PAGE_BYTES)
            .await?;
        Ok(Pulled { entries, head })
    }

    /// Checks each frame `uploader` pushes to `space`, one by one, and
    /// appends the accepted ones in order. One result per frame: a refused
    /// frame does not stop the frames after it.
    pub async fn push(&self, uploader: MemberId, space: SpaceId, frames: Vec<Vec<u8>>) -> Push {
        let frames = frames.into_iter().map(PushFrame::Bytes).collect();
        self.push_frames(uploader, space, frames).await
    }

    /// As [`Relay::push`], with frames that may name an upload (RFC 0007,
    /// "Large changes"). An upload is taken when its frame's turn comes,
    /// whatever its result: a push names an upload once.
    pub async fn push_frames(
        &self,
        uploader: MemberId,
        space: SpaceId,
        frames: Vec<PushFrame>,
    ) -> Push {
        let mut push = Push {
            results: Vec::with_capacity(frames.len()),
            added: Vec::new(),
        };
        for frame in frames {
            let frame = match frame {
                PushFrame::Bytes(bytes) => Ok(bytes),
                PushFrame::Upload(id) => self.take_upload(uploader, space, id).await,
            };
            let pushed = match frame {
                Ok(frame) => self.push_frame(uploader, space, frame).await,
                Err(code) => Err(code),
            };
            let result = match pushed {
                Ok((result, added)) => {
                    for member in added {
                        if !push.added.contains(&member) {
                            push.added.push(member);
                        }
                    }
                    result
                }
                Err(code) => Pushed::Rejected(code),
            };
            push.results.push(result);
        }
        push
    }

    /// One frame: the checks that need only the frame, then, against the
    /// space as it stands at its head, the checks of the uploader, the
    /// author and the membership rules, and an append conditional on that
    /// head. When another append overtook it, the space has changed, so it
    /// checks again. With the result come the members the append made
    /// current.
    async fn push_frame(
        &self,
        uploader: MemberId,
        space: SpaceId,
        frame: Vec<u8>,
    ) -> Result<(Pushed, Vec<MemberId>), ErrorCode> {
        if frame.len() > self.config.max_frame {
            return Err(ErrorCode::TooLarge);
        }
        let change = Change::decode(&frame).map_err(|_| ErrorCode::Malformed)?;
        let header = change.header();
        if header.space != space {
            return Err(ErrorCode::Malformed);
        }
        // A suite, kind, header format or "must understand" key the relay
        // does not know: it cannot check the change.
        if header.suite != seal::SUITE || !header.foldable() {
            return Err(ErrorCode::UnsupportedSuite);
        }
        for _ in 0..RETRIES {
            let (expected_head, checked) = match self.store.head(space).await? {
                None => (0, self.check_genesis(uploader, &change).await?),
                Some(head) => {
                    // A push is idempotent (RFC 0007, "Push"): a change the
                    // log holds is a duplicate. Its own author learns that
                    // even after the change ended its membership, as its
                    // leave does, when the answer to the first push was lost
                    // (NOC-276); anyone else must be a current member first.
                    let held = self.store.find(space, change.id()).await?;
                    if let Some(position) = held
                        && header.author == uploader
                    {
                        return Ok((Pushed::Duplicate(position), Vec::new()));
                    }
                    self.check_uploader(uploader, space).await?;
                    if let Some(position) = held {
                        return Ok((Pushed::Duplicate(position), Vec::new()));
                    }
                    (head, self.check_change(space, &change).await?)
                }
            };
            let Checked {
                effects,
                added,
                shredded,
                known,
            } = checked;
            let entry = NewEntry {
                change: change.id(),
                accepted_at: (self.config.clock)(),
                author: header.author,
                kind: header.kind,
                frame: frame.clone(),
            };
            let accepted_at = entry.accepted_at;
            match self
                .store
                .append(space, expected_head, vec![entry], effects)
                .await?
            {
                AppendOutcome::Appended { head } => {
                    // The space's memory now holds the change it appended,
                    // so the next request reads and resolves nothing more.
                    if let Some(mut known) = known {
                        let appended = LogEntry {
                            position: head,
                            change: change.id(),
                            accepted_at,
                            author: header.author,
                            kind: header.kind,
                            frame,
                        };
                        known.entries.push((appended, change));
                        self.keep(space, known);
                    }
                    // A shred is final when accepted, so its record goes
                    // now (RFC 0008, "A shred is final when accepted"). The
                    // append stands whatever the deletion does; the next
                    // control change deletes what is left.
                    if !shredded.is_empty() {
                        let _ = self.delete_shredded(space, &shredded).await;
                    }
                    return Ok((Pushed::Accepted(head), added));
                }
                AppendOutcome::Duplicate { position, .. } => {
                    return Ok((Pushed::Duplicate(position), Vec::new()));
                }
                AppendOutcome::HeadMoved(_) => continue,
                // The account already created its one space.
                AppendOutcome::GuestSpaceTaken => return Err(ErrorCode::NotAllowed),
                // Another genesis spent the admission's last space.
                AppendOutcome::AdmissionSpent => return Err(ErrorCode::NotAllowed),
            }
        }
        Err(ErrorCode::Unavailable)
    }

    /// A change to a space the relay does not hold: only its genesis, pushed
    /// by its creator, a member of an account the relay allows, or of an
    /// account that may create its one space ([`Relay::guest`]; RFC 0007,
    /// "Who may create a space"), and valid by RFC 0008's rules for a
    /// genesis.
    async fn check_genesis(
        &self,
        uploader: MemberId,
        change: &Change,
    ) -> Result<Checked, ErrorCode> {
        let genesis = match control_body(change) {
            Ok(ControlBody {
                entry: Entry::Genesis(genesis),
                ..
            }) => genesis,
            _ => return Err(ErrorCode::UnknownSpace),
        };
        if genesis.creator.id() != uploader {
            return Err(ErrorCode::NotMember);
        }
        // A lost device's certificate, whose statement an account key with
        // a higher number replaced (RFC 0015, "The account's identity").
        let standing = match genesis.certificate.statement.as_deref() {
            Some(statement) => self.standing(statement).await?,
            None => Standing::Seen,
        };
        if let Standing::Superseded = standing {
            return Err(ErrorCode::NotAllowed);
        }
        let identity = identity(&genesis.certificate);
        // The allowlist, then an admission that holds, then the guest's one
        // space (RFC 0015, "How the relay takes it"; pm, 2026-11-23,
        // NOC-469).
        let (admitted, guest) = match self.allowed(&genesis.certificate) {
            true => (None, false),
            false => match self.admitted_space(identity).await? {
                Some(effect) => (Some(effect), false),
                None if self.guest(uploader).await? => (None, true),
                None => return Err(ErrorCode::NotAllowed),
            },
        };
        let resolved = membership::resolve(change.header().space, [change]);
        verdict(resolved.verdict(change.id()))?;
        let mut checked = Checked::new(&resolved, &BTreeSet::new());
        // The one space of an account the relay does not list: the append
        // records it by the account's identity, and holds only if the
        // account has none yet.
        if guest {
            checked.effects.push(Effect::GuestSpace(identity));
        }
        checked.effects.extend(admitted);
        checked.effects.extend(standing.effect());
        Ok(checked)
    }

    /// How a statement's number stands against the highest the relay has
    /// seen for its identity (RFC 0015, "The account's identity").
    async fn standing(&self, statement: &AccountKeyStatement) -> Result<Standing, ErrorCode> {
        let stored = self.store.statement(statement.recovery_key).await?;
        Ok(match stored {
            Some(stored) if stored > statement.number => Standing::Superseded,
            Some(stored) if stored == statement.number => Standing::Seen,
            _ => Standing::New(Effect::Statement {
                identity: statement.recovery_key,
                number: statement.number,
            }),
        })
    }

    /// Whether the allowlist holds the identity of the account that issued
    /// `certificate`, or its account key (RFC 0015, "The account's
    /// identity").
    fn allowed(&self, certificate: &Certificate) -> bool {
        let allowed = &self.config.allowed_accounts;
        allowed.contains(&identity(certificate)) || allowed.contains(&certificate.account_key)
    }

    /// Whether `member` currently belongs to a space that an account the
    /// relay allows created: its account, which the relay does not list,
    /// may then create one space, its account space (RFC 0007, "Who may
    /// create a space"; Carsten, 2026-11-12, NOC-286). The relay cannot
    /// tell what kind of space that is, since the genesis seals the model
    /// id, and does not need to.
    async fn guest(&self, member: MemberId) -> Result<bool, ErrorCode> {
        for space in self.store.members_of(member).await? {
            let first = self.store.read_controls(space, 0, 1).await?;
            let Some(genesis) = first.first() else {
                continue;
            };
            let Ok(change) = Change::decode(&genesis.frame) else {
                continue;
            };
            if let Ok(ControlBody {
                entry: Entry::Genesis(genesis),
                ..
            }) = control_body(&change)
                && self.allowed(&genesis.certificate)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The uploader or reader is a current member of the space.
    pub(crate) async fn check_uploader(
        &self,
        uploader: MemberId,
        space: SpaceId,
    ) -> Result<(), ErrorCode> {
        match self.store.member(space, uploader).await? {
            Some(row) if row.current => Ok(()),
            _ => Err(ErrorCode::NotMember),
        }
    }

    /// A change to a space the relay holds. A sealed change: its signature
    /// verifies with its author's key from the membership table, and its
    /// author may write it (RFC 0008, "Sealed changes"). A control change:
    /// `resolve` over the space's control changes and this one accepts it,
    /// which for a shred entry includes its second account's sign-off; the
    /// new membership table is the append's effect. The members current
    /// after it and not before were added by it.
    async fn check_change(&self, space: SpaceId, change: &Change) -> Result<Checked, ErrorCode> {
        let header = change.header();
        if header.kind == Kind::SEALED {
            let Some(row) = self.store.member(space, header.author).await? else {
                return Err(ErrorCode::AuthorNotMember);
            };
            let row = record::decode(&row).map_err(|_| ErrorCode::Unavailable)?;
            seal::verify(change, &row.state.key).map_err(|_| ErrorCode::BadSignature)?;
            if !row.admits(header) {
                return Err(ErrorCode::AuthorNotMember);
            }
            return Ok(Checked::default());
        }
        if let Entry::Genesis(_) = control_body(change)?.entry {
            return Err(ErrorCode::SpaceExists);
        }
        let mut known = self.known(space).await?;
        // A person-key entry after the whole space is added to the fold
        // the memory holds (NOC-497); anything else resolves the space.
        let resolved = match known.resolver.add([change]) {
            Some(resolved) => resolved,
            None => {
                let mut controls: Vec<&Change> = known.entries.iter().map(|(_, c)| c).collect();
                controls.push(change);
                known.resolver.resolve(controls)
            }
        };
        let before = &known.resolved;
        let checked = match verdict(resolved.verdict(change.id())) {
            Ok(()) => self.not_too_early(space, change, &resolved).await,
            Err(code) => Err(code),
        };
        let mut checked = checked.map(|()| {
            let mut checked = Checked::new(&resolved, &current(before));
            let dropped = record::dropped(before, &resolved);
            checked
                .effects
                .extend(dropped.into_iter().map(Effect::Member));
            checked
        });
        known.resolved = resolved;
        // An add or a statement entry may bring a newer statement.
        if let Ok(checked) = &mut checked
            && let Some(statement) = statement_in(&control_body(change)?.entry)
        {
            checked
                .effects
                .extend(self.standing(statement).await?.effect());
        }
        // The memory is kept once the change is appended, with it (see
        // `push_frame`). The resolver remembers a refused change's
        // judgement too, and a change another append beat to the head is
        // not in the log; both are forgotten with the space rather than
        // kept.
        if let Ok(checked) = &mut checked {
            checked.known = Some(known);
        }
        checked
    }

    /// Refuses with `too_early` an erasure decision that finalizes a
    /// provisional shred less than [`FINALIZE_AFTER`], by the relay's clock,
    /// after the relay accepted that shred: its "accepted at" in the log
    /// (RFC 0007, "What the relay checks"; Carsten, 2026-11-11, NOC-230).
    /// A take-back needs no wait.
    async fn not_too_early(
        &self,
        space: SpaceId,
        change: &Change,
        resolved: &membership::Resolved,
    ) -> Result<(), ErrorCode> {
        let Entry::ErasureDecision(decision) = control_body(change)?.entry else {
            return Ok(());
        };
        let provisional = resolved
            .person_keys()
            .any(|(_, key)| key.shred == Some(decision.shred) && key.provisional);
        if !decision.finalize || !provisional {
            return Ok(());
        }
        let Some(position) = self.store.find(space, decision.shred).await? else {
            return Err(ErrorCode::Unavailable);
        };
        let shred = self
            .store
            .read_controls(space, position - 1, 1)
            .await?
            .into_iter()
            .find(|entry| entry.change == decision.shred)
            .ok_or(ErrorCode::Unavailable)?;
        let now = (self.config.clock)();
        match now.saturating_sub(shred.accepted_at) < FINALIZE_AFTER {
            true => Err(ErrorCode::TooEarly),
            false => Ok(()),
        }
    }
}

/// The control body of a change: malformed when it is not one, not
/// understood (an entry type or key this relay does not know) when it
/// cannot check it.
pub(crate) fn control_body(change: &Change) -> Result<ControlBody, ErrorCode> {
    if change.header().kind != Kind::CONTROL {
        return Err(ErrorCode::UnknownSpace);
    }
    ControlBody::decode(&change.header().payload).map_err(|error| match error {
        BodyError::Malformed(_) => ErrorCode::Malformed,
        BodyError::NotUnderstood => ErrorCode::UnsupportedSuite,
    })
}

/// The relay's answer to `resolve`'s verdict on a control change.
fn verdict(verdict: Option<&Verdict>) -> Result<(), ErrorCode> {
    match verdict {
        Some(Verdict::Accepted | Verdict::Lost) => Ok(()),
        Some(Verdict::Parked) => Err(ErrorCode::UnsupportedSuite),
        Some(Verdict::Rejected(Rejection::Malformed)) => Err(ErrorCode::Malformed),
        Some(Verdict::Rejected(Rejection::BadSignature)) => Err(ErrorCode::BadSignature),
        Some(Verdict::Rejected(Rejection::UnknownAuthor)) => Err(ErrorCode::AuthorNotMember),
        // A shred over a gap in its causal past waits for its verdict, so
        // the relay does not accept it yet (NOC-391).
        Some(Verdict::Rejected(_) | Verdict::Waiting) | None => Err(ErrorCode::MembershipRule),
    }
}

/// What a change that passed its checks writes besides the log, the
/// members it makes current, and the person keys its space's state names
/// as shredded, whose records the relay deletes once the change is
/// appended.
#[derive(Default)]
struct Checked {
    effects: Vec<Effect>,
    added: Vec<MemberId>,
    shredded: BTreeSet<[u8; 16]>,
    /// The space's memory with this change resolved, to keep once the
    /// change is appended.
    known: Option<Known>,
}

impl Checked {
    /// The membership table of a resolved space, as the append's effects,
    /// and its current members that were not current `before`.
    fn new(resolved: &membership::Resolved, before: &BTreeSet<MemberId>) -> Checked {
        let records = record::records(resolved);
        let added = records
            .iter()
            .filter(|row| row.current && !before.contains(&row.member))
            .map(|row| row.member)
            .collect();
        let effects = records.into_iter().map(Effect::Member).collect();
        let shredded = resolved
            .person_keys()
            // A provisional shred keeps the record until an accepted
            // finalize (RFC 0008, "A shred is final when accepted").
            .filter(|(_, key)| key.destroyed())
            .map(|(id, _)| id)
            .collect();
        Checked {
            effects,
            added,
            shredded,
            known: None,
        }
    }
}

/// The current members of a resolved space.
fn current(resolved: &membership::Resolved) -> BTreeSet<MemberId> {
    record::records(resolved)
        .into_iter()
        .filter(|row| row.current)
        .map(|row| row.member)
        .collect()
}
