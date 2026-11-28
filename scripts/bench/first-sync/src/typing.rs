//! A simulated typist in an editor bound to a rich-text field, as NOC-546
//! item 7 measured it: a `paragraph` element holding an XmlText in the root
//! fragment `default`, one insert per keystroke, a new paragraph now and
//! then, bold on about 3% of words. The binding's write rule decides when
//! an update is written: after `PAUSE_MS` without an edit, or `MAX_HOLD_MS`
//! after the first unwritten edit (packages/sdk/src/richText/binding.ts).
//! Time is simulated, so a write costs no waiting. This is item 7's
//! "typical" profile: keystrokes 120–330 ms apart, with thinking pauses
//! between words and sentences.

use std::collections::HashMap;
use std::sync::Arc;

use yrs::types::text::Text;
use yrs::{
    Any, ClientID, Doc, Options, ReadTxn, StateVector, Transact, XmlElementPrelim, XmlFragment,
    XmlFragmentRef, XmlTextPrelim, XmlTextRef,
};

/// The binding's write rule (packages/sdk/src/richText/binding.ts:36-39).
const PAUSE_MS: u64 = 500;
const MAX_HOLD_MS: u64 = 2000;

/// A small deterministic generator (xorshift64*), so every run types the
/// same text.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number in `low..=high`.
    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }

    /// True with probability `percent` / 100.
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// One edit the typist makes.
enum Edit {
    Char(char),
    Bold { len: u32 },
    Paragraph,
}

/// A typist at one document: the Yjs document under the lease's client id,
/// the paragraph it types into, and the simulated clock.
pub struct Typist {
    doc: Doc,
    root: XmlFragmentRef,
    paragraph: Option<XmlTextRef>,
    /// What the field held at the last write.
    written: StateVector,
    rng: Rng,
    /// The simulated time, in ms.
    now: u64,
    /// When the oldest and the newest unwritten edit happened.
    first_unwritten: Option<u64>,
    last_edit: u64,
    /// The words of the sentence still to type, and the edits of the word
    /// being typed.
    queue: std::collections::VecDeque<(u64, Edit)>,
    sentences_in_paragraph: u32,
    /// How many characters were typed.
    pub chars: u64,
}

impl Typist {
    pub fn new(client: u64, seed: u64) -> Typist {
        let doc = Doc::with_options(Options {
            client_id: ClientID::new(client),
            ..Options::default()
        });
        let root = doc.get_or_insert_xml_fragment("default");
        let written = doc.transact().state_vector();
        Typist {
            doc,
            root,
            paragraph: None,
            written,
            rng: Rng::new(seed),
            now: 0,
            first_unwritten: None,
            last_edit: 0,
            queue: Default::default(),
            sentences_in_paragraph: 0,
            chars: 0,
        }
    }

    /// The simulated minutes typed so far.
    pub fn minutes(&self) -> f64 {
        self.now as f64 / 60_000.0
    }

    /// Types until the binding writes, and gives the update it writes.
    pub fn next_update(&mut self) -> Vec<u8> {
        loop {
            if self.queue.is_empty() {
                self.plan_sentence();
            }
            let (gap, _) = self.queue.front().expect("a planned edit");
            let at = self.now + gap;
            if let Some(first) = self.first_unwritten {
                // The binding's timer fires before the next keystroke.
                let due = (self.last_edit + PAUSE_MS).min(first + MAX_HOLD_MS);
                if due <= at {
                    self.now = due;
                    self.first_unwritten = None;
                    return self.update();
                }
            }
            let (_, edit) = self.queue.pop_front().expect("a planned edit");
            self.now = at;
            self.apply(edit);
            self.last_edit = at;
            self.first_unwritten.get_or_insert(at);
        }
    }

    fn update(&mut self) -> Vec<u8> {
        let txn = self.doc.transact();
        let update = txn.encode_state_as_update_v1(&self.written);
        self.written = txn.state_vector();
        update
    }

    /// Plans one sentence: its words, each keystroke 120–330 ms after the
    /// one before, a thinking pause now and then between words, a longer
    /// one after the sentence, and sometimes a new paragraph before it.
    fn plan_sentence(&mut self) {
        let new_paragraph =
            self.paragraph.is_none() || (self.sentences_in_paragraph >= 3 && self.rng.chance(30));
        if new_paragraph {
            self.queue
                .push_back((self.rng.range(700, 2000), Edit::Paragraph));
            self.sentences_in_paragraph = 0;
        }
        self.sentences_in_paragraph += 1;
        let words = self.rng.range(6, 16);
        for word in 0..words {
            let len = self.rng.range(2, 9);
            for i in 0..len {
                let letter = (b'a' + (self.rng.next() % 26) as u8) as char;
                let letter = match (word, i) {
                    (0, 0) => letter.to_ascii_uppercase(),
                    _ => letter,
                };
                let gap = match i {
                    // A thinking pause between words, about one word in five.
                    0 if word > 0 && self.rng.chance(20) => self.rng.range(600, 1500),
                    _ => self.rng.range(120, 330),
                };
                self.queue.push_back((gap, Edit::Char(letter)));
            }
            if self.rng.chance(3) {
                // Bold on the word just typed: its length is known when it
                // is applied, so the start is counted back from the end.
                self.queue
                    .push_back((self.rng.range(400, 900), Edit::Bold { len: len as u32 }));
            }
            let end = if word + 1 == words { '.' } else { ' ' };
            self.queue
                .push_back((self.rng.range(120, 330), Edit::Char(end)));
            if end == '.' {
                // The pause after a sentence, before the space that starts
                // the next one.
                self.queue
                    .push_back((self.rng.range(700, 2000), Edit::Char(' ')));
            }
        }
    }

    fn apply(&mut self, edit: Edit) {
        let mut txn = self.doc.transact_mut();
        match edit {
            Edit::Paragraph => {
                let end = self.root.len(&txn);
                let element = self
                    .root
                    .insert(&mut txn, end, XmlElementPrelim::empty("paragraph"));
                self.paragraph = Some(element.insert(&mut txn, 0, XmlTextPrelim::new("")));
            }
            Edit::Char(c) => {
                let text = self.paragraph.as_ref().expect("a paragraph");
                let end = text.len(&txn);
                let mut buffer = [0; 4];
                text.insert(&mut txn, end, c.encode_utf8(&mut buffer));
                self.chars += 1;
            }
            Edit::Bold { len, .. } => {
                let text = self.paragraph.as_ref().expect("a paragraph");
                let end = text.len(&txn);
                let start = end.saturating_sub(len);
                let bold: HashMap<Arc<str>, Any> =
                    HashMap::from([(Arc::from("bold"), Any::Map(Default::default()))]);
                text.format(&mut txn, start, end - start, bold);
            }
        }
    }
}
