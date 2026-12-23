//! A Rust device for the end-to-end test with a browser (NOC-178,
//! `scripts/sdk-browser-rust/`): a database of the Rust SDK, in memory, of
//! its own account, syncing with the relay at a URL, that the test drives
//! one command per line on stdin. Each answer is one line on stdout:
//! `ok …` or `err …`. Not part of the SDK: only the test builds and runs it.
//!
//! ```text
//! browser_peer <model.lock.json> <relay url> [agent]
//! ```
//!
//! On start it pauses syncing and writes `invitation <text>`, so that the
//! test can start the relay allowing this account, then `resume`s it. With
//! `agent`, the database is an agent waiting to be paired, of no account
//! yet, as a cloud session without a browser is (NOC-1004).
//!
//! - `resume`: resumes syncing; `ok` once connected.
//! - `create`: a space with one task; `ok <space> <task>`.
//! - `add <space> <invitation> <fingerprint>`: adds the invitation's member
//!   as a writer. The account is new to this database, so the first add is
//!   refused with `UnknownAccount` and its fingerprint, which must be the one
//!   the test passes, as a person compares it; then it adds with it. `ok
//!   <notice code>`.
//! - `synced`: `ok` once connected with no change unconfirmed.
//! - `holds <space> <task>`: `ok` once the space holds the task.
//! - `update <space> <task>`: this device's concurrent write; `ok`.
//! - `refer <space> <task> <target space> <target>`: sets the task's
//!   `customer` reference to the target; `refer <space> <task> null`
//!   clears it; `ok`.
//! - `read <space> <task>...`: the tasks as JSON, a task's `project` link
//!   as its object id and its `customer` reference as `{"space", "id"}`;
//!   `ok <json>`.
//! - `fingerprint`: this device's account fingerprint, as `members.add`
//!   shows it with `unknownAccount`; `ok <fingerprint>`.
//! - `identity`: this device's account identity, 64 hexadecimal digits,
//!   which a new device waits for with `wait_for_pairing`; `ok <identity>`.
//! - `pair <invitation>`: pairs the new device whose invitation a person
//!   scanned, as a device, the answer through the relay
//!   (`pair_through_relay`, NOC-993); `ok <space>...`, the spaces it added
//!   the new device to.
//! - `follow`: follows the account's pairing requests, so that the relay
//!   serves its mailbox; `ok`.
//! - `challenge`: waits for the first pairing request and challenges it, so
//!   that the new device shows its two words (RFC 0019, "The challenge");
//!   `ok <first> <second>`, the positions.
//! - `accept <word> <word>`: accepts the challenged request with the two
//!   words the new device shows, in their order; `ok <space>...`, the spaces
//!   it added the new device to.
//! - `request <identity>`: on a database waiting to be paired, posts its
//!   request to the account's pairing mailbox, once a device of the account
//!   follows it; `ok`.
//! - `shown`: waits until a device of the account challenged the request;
//!   `ok <word> <word>`, the two words this database shows.
//! - `completed`: waits until the pairing completed; `ok <notice code>...`.
//! - `create-in <space>`: a task in a space this database holds; `ok
//!   <task>`.
//!
//! Built with the compiler cfg `ncdb_rich_text`, as `scripts/sdk-browser/peer.mjs`
//! builds it, for a lock whose tasks have a rich-text `body` (NOC-591):
//!
//! - `rich <space> <markdown>`: a task whose `body` is a first document
//!   written with `RichText::from_markdown` from the rest of the line;
//!   `ok <task>`.
//! - `markdown <space> <task>`: the task's `body` as Markdown, a JSON string,
//!   or `null` while nothing was written to it; `ok <json>`.

use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::str::FromStr;
use std::time::{Duration, Instant};

use nocentraldb::{
    AddMember, Connection, Db, ErrorCode, IncomingPairing, Invitation, ObjectId, OpenOptions,
    PairKind, PairingRequest, Reference, Role, Space, SpaceId, Value,
};

/// The pairing requests this device follows, the one it challenged, and
/// the request this database posted while waiting to be paired.
#[derive(Default)]
struct Mailbox {
    followed: Option<Box<dyn std::any::Any>>,
    challenged: Option<IncomingPairing>,
    posted: Option<std::rc::Rc<PairingRequest>>,
}

thread_local! {
    static MAILBOX: RefCell<Mailbox> = RefCell::default();
}

/// How long a command waits for syncing.
const WAIT: Duration = Duration::from_secs(30);

/// The output of an SDK future, which is ready at its first poll: every
/// call of the SDK finishes on the device; syncing runs on its own thread.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// The output of an SDK future that waits for the relay, polled on this
/// thread, which sleeps until the future wakes it or [`WAIT`] passes.
fn wait<F: std::future::Future>(future: F) -> Result<F::Output, String> {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let start = Instant::now();
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return Ok(output);
        }
        if start.elapsed() > WAIT {
            return Err("the relay did not answer in time".into());
        }
        std::thread::park_timeout(Duration::from_millis(100));
    }
}

/// Waits until `done` holds, or fails after [`WAIT`].
fn eventually(what: &str, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > WAIT {
            return Err(format!("{what}: not in time"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn space(db: &Db, id: &str) -> Result<Space, String> {
    let id = SpaceId::from_str(id).map_err(|e| format!("{e}"))?;
    now(db.spaces().get(id)).map_err(|e| format!("{e}"))
}

fn task(id: &str) -> Result<ObjectId, String> {
    ObjectId::from_str(id).map_err(|e| format!("{e}"))
}

/// A JSON string of plain text.
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A task as the test compares it with the browser's read.
fn read(project: &Space, id: ObjectId) -> Result<String, String> {
    let Some(object) = now(project.get("tasks", id)).map_err(|e| format!("{e}"))? else {
        return Ok("null".into());
    };
    let text = |name| -> Result<String, String> {
        Ok(
            match object.get::<&str>(name).map_err(|e| format!("{e}"))? {
                Some(text) => json(text),
                None => "null".into(),
            },
        )
    };
    let priority = match object.get::<i64>("priority").map_err(|e| format!("{e}"))? {
        Some(n) => n.to_string(),
        None => "null".into(),
    };
    let mut tags: Vec<String> = Vec::new();
    if let Some(elements) = object.get::<&[Value]>("tags").map_err(|e| format!("{e}"))? {
        for element in elements {
            let tag: &str = element.try_into().map_err(|e| format!("{e}"))?;
            tags.push(tag.to_owned());
        }
    }
    tags.sort();
    let tags: Vec<String> = tags.iter().map(|t| json(t)).collect();
    // A link reads as an object id; one written as anything else is refused
    // here as another kind (NOC-353).
    let project = match object
        .get::<ObjectId>("project")
        .map_err(|e| format!("project: {e}"))?
    {
        Some(id) => json(&id.to_string()),
        None => "null".into(),
    };
    // A reference reads as a Reference; one written as anything else is
    // refused here as another kind (NOC-354).
    let customer = match object
        .get::<Reference>("customer")
        .map_err(|e| format!("customer: {e}"))?
    {
        Some(reference) => format!(
            "{{\"space\":{},\"id\":{}}}",
            json(&reference.space.to_string()),
            json(&reference.id.to_string())
        ),
        None => "null".into(),
    };
    Ok(format!(
        "{{\"id\":{},\"deleted\":{},\"title\":{},\"status\":{},\"priority\":{},\"tags\":[{}],\"project\":{},\"customer\":{}}}",
        json(&object.id().to_string()),
        object.deleted(),
        text("title")?,
        text("status")?,
        priority,
        tags.join(","),
        project,
        customer
    ))
}

/// The request this database posted with `request`.
fn posted() -> Result<std::rc::Rc<PairingRequest>, String> {
    MAILBOX
        .with(|mailbox| mailbox.borrow().posted.clone())
        .ok_or_else(|| "no request posted".to_owned())
}

fn command(db: &Db, line: &str) -> Result<String, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["resume"] => {
            now(db.sync().resume());
            eventually("connected", || {
                db.sync().current().connection == Connection::Connected
            })?;
            Ok(String::new())
        }
        ["create"] => {
            let project = now(db.spaces().create()).map_err(|e| format!("{e}"))?;
            let written = now(project.write(|tx| {
                tx.create(
                    "tasks",
                    [
                        ("title", Value::from("from Rust")),
                        ("status", Value::from("open")),
                        ("priority", Value::from(1)),
                        ("tags", Value::add(["rust"])),
                    ],
                )?;
                Ok(())
            }))
            .map_err(|e| format!("{e}"))?;
            Ok(format!("{} {}", project.id(), written.ids[0]))
        }
        ["add", project, invitation, fingerprint @ ..] => {
            let project = space(db, project)?;
            let invitation = Invitation::from_str(invitation).map_err(|e| format!("{e}"))?;
            let unconfirmed = AddMember {
                role: Role::Writer,
                fingerprint: None,
            };
            let refused = match now(project.members().add(&invitation, unconfirmed)) {
                Ok(_) => return Err("added without a confirmed fingerprint".into()),
                Err(error) if error.code() == ErrorCode::UnknownAccount => error,
                Err(error) => return Err(format!("{error}")),
            };
            let shown = *refused
                .fingerprint()
                .ok_or("UnknownAccount without a fingerprint")?;
            // A person compares the fingerprint the browser shows.
            if shown.to_string() != fingerprint.join(" ") {
                return Err(format!(
                    "the fingerprints differ: {shown} here, {} in the browser",
                    fingerprint.join(" ")
                ));
            }
            let confirmed = AddMember {
                role: Role::Writer,
                fingerprint: Some(shown),
            };
            let notice =
                now(project.members().add(&invitation, confirmed)).map_err(|e| format!("{e}"))?;
            Ok(format!("{:?}", notice.code))
        }
        ["synced"] => {
            eventually("synced", || {
                let status = db.sync().current();
                status.connection == Connection::Connected && status.unconfirmed == 0
            })?;
            Ok(String::new())
        }
        ["holds", project, id] => {
            let id = task(id)?;
            let mut held = None;
            eventually("the space and the task are held", || {
                held = space(db, project)
                    .ok()
                    .filter(|p| matches!(now(p.get("tasks", id)), Ok(Some(_))));
                held.is_some()
            })?;
            Ok(String::new())
        }
        ["update", project, id] => {
            let project = space(db, project)?;
            let id = task(id)?;
            now(project.write(|tx| {
                tx.update(
                    "tasks",
                    id,
                    [
                        ("title", Value::from("Rust's title")),
                        ("tags", Value::add(["x"])),
                    ],
                )?;
                Ok(())
            }))
            .map_err(|e| format!("{e}"))?;
            Ok(String::new())
        }
        ["refer", project, id, target @ ..] => {
            let project = space(db, project)?;
            let id = task(id)?;
            let value = match target {
                ["null"] => Value::clear(),
                [target_space, target] => Value::from(Reference::new(
                    SpaceId::from_str(target_space).map_err(|e| format!("{e}"))?,
                    task(target)?,
                )),
                _ => return Err(format!("unknown command: {line}")),
            };
            now(project.update("tasks", id, [("customer", value)])).map_err(|e| format!("{e}"))?;
            Ok(String::new())
        }
        ["read", project, ids @ ..] => {
            let project = space(db, project)?;
            let mut read_ = Vec::new();
            for id in ids {
                read_.push(read(&project, task(id)?)?);
            }
            Ok(format!("[{}]", read_.join(",")))
        }
        ["fingerprint"] => Ok(now(db.invitation()).fingerprint().to_string()),
        ["identity"] => db.account().identity().ok_or("no account identity".into()),
        ["pair", invitation] => {
            let invitation = Invitation::from_str(invitation).map_err(|e| format!("{e}"))?;
            let paired = wait(
                db.account()
                    .pair_through_relay(PairKind::Device, &invitation),
            )?
            .map_err(|e| format!("{e}"))?;
            let added: Vec<String> = paired.added.iter().map(|(s, _)| s.to_string()).collect();
            Ok(added.join(" "))
        }
        ["follow"] => {
            let account = db.account();
            let requests = account.pairing_requests().map_err(|e| format!("{e}"))?;
            let followed: Box<dyn std::any::Any> = Box::new(requests.subscribe());
            MAILBOX.with(|mailbox| mailbox.borrow_mut().followed = Some(followed));
            Ok(String::new())
        }
        ["challenge"] => {
            let account = db.account();
            let requests = account.pairing_requests().map_err(|e| format!("{e}"))?;
            eventually("a pairing request", || !requests.current().is_empty())?;
            let request = requests.current().remove(0);
            let [first, second] = wait(request.challenge())?.map_err(|e| format!("{e}"))?;
            MAILBOX.with(|mailbox| mailbox.borrow_mut().challenged = Some(request));
            Ok(format!("{first} {second}"))
        }
        ["accept", first, second] => {
            let request = MAILBOX
                .with(|mailbox| mailbox.borrow_mut().challenged.take())
                .ok_or("no challenged request")?;
            let paired = wait(request.accept([first, second]))?.map_err(|e| format!("{e}"))?;
            let added: Vec<String> = paired.added.iter().map(|(s, _)| s.to_string()).collect();
            Ok(added.join(" "))
        }
        ["request", identity] => {
            let start = Instant::now();
            let request = loop {
                match wait(db.account().request_pairing(identity))? {
                    Ok(request) => break request,
                    Err(error)
                        if error.code() == ErrorCode::UnknownMailbox && start.elapsed() < WAIT =>
                    {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Err(error) => return Err(format!("{error}")),
                }
            };
            let request = std::rc::Rc::new(request);
            MAILBOX.with(|mailbox| mailbox.borrow_mut().posted = Some(request));
            Ok(String::new())
        }
        ["shown"] => {
            let request = posted()?;
            let challenge = wait(request.challenged())?.map_err(|e| format!("{e}"))?;
            Ok(challenge.words().join(" "))
        }
        ["completed"] => {
            let request = posted()?;
            let notices = wait(request.completed())?.map_err(|e| format!("{e}"))?;
            let codes: Vec<String> = notices.iter().map(|n| format!("{:?}", n.code)).collect();
            Ok(codes.join(" "))
        }
        ["create-in", project] => {
            let project = space(db, project)?;
            let written = now(project.create("tasks", [("title", Value::from("from Rust"))]))
                .map_err(|e| format!("{e}"))?;
            Ok(written.ids[0].to_string())
        }
        #[cfg(ncdb_rich_text)]
        ["rich", project, _, ..] => {
            let markdown = line
                .trim_start()
                .strip_prefix("rich")
                .and_then(|rest| rest.trim_start().strip_prefix(*project))
                .map(str::trim)
                .ok_or_else(|| format!("unknown command: {line}"))?;
            let project = space(db, project)?;
            let written = now(project.create(
                "tasks",
                [("body", nocentraldb::RichText::from_markdown(markdown))],
            ))
            .map_err(|e| format!("{e}"))?;
            Ok(written.ids[0].to_string())
        }
        #[cfg(ncdb_rich_text)]
        ["markdown", project, id] => {
            let project = space(db, project)?;
            let object = now(project.get("tasks", task(id)?))
                .map_err(|e| format!("{e}"))?
                .ok_or("no such task")?;
            Ok(
                match object
                    .get::<nocentraldb::RichText>("body")
                    .map_err(|e| format!("body: {e}"))?
                {
                    Some(body) => json(body.markdown()),
                    None => "null".into(),
                },
            )
        }
        _ => Err(format!("unknown command: {line}")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (lock, relay, agent) = match args.as_slice() {
        [lock, relay] => (lock, relay, false),
        [lock, relay, agent] if agent == "agent" => (lock, relay, true),
        _ => {
            eprintln!("usage: browser_peer <model.lock.json> <relay url> [agent]");
            std::process::exit(2);
        }
    };
    let lock = std::fs::read_to_string(lock).expect("the lock reads");
    let options = OpenOptions::new(&lock).in_memory().relay(relay);
    let options = match agent {
        true => options.pairing().agent(),
        false => options,
    };
    let db = now(Db::open(options)).expect("the database opens");
    now(db.sync().pause());
    let invitation = now(db.invitation());
    let mut out = std::io::stdout().lock();
    writeln!(out, "invitation {invitation}").expect("stdout");
    out.flush().expect("stdout");
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        if line.trim() == "quit" {
            break;
        }
        let answer = match command(&db, &line) {
            Ok(text) if text.is_empty() => "ok".to_owned(),
            Ok(text) => format!("ok {text}"),
            Err(why) => format!("err {why}"),
        };
        writeln!(out, "{answer}").expect("stdout");
        out.flush().expect("stdout");
    }
}
