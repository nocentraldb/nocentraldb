//! Markdown read back as blocks (RFC 0013, "An agent: anchored edits",
//! step 3): CommonMark with GitHub's tables, strikethrough and task lists,
//! into TipTap's standard vocabulary, the names the core's rendering
//! writes. A mention's link form `[@](ncdb:<space id>/<object id>)` reads
//! as a mention, its scheme in any case; any other `ncdb:` link is refused,
//! in a first document (NOC-536, NOC-612) and where an edit writes it
//! (NOC-574). A tag the edit keeps reads as the sentinel of
//! [`super::kept`], and as that tag's atoms or block. An empty block tag
//! in the form the rendering writes for a node without content or
//! attributes, `<name></name>`, reads as that node where a block may
//! stand, when the field's vocabulary declares the name and the rendering
//! writes a node of that name as a tag (NOC-903); inline, in a heading or
//! in a table cell it is refused. Any other HTML, images and anything else
//! the rendering never writes read as nothing: the edit is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use super::kept::{SENTINEL, Unit};
use super::view::{Atom, Block, Content, Mark, drops_empty, is_id, writable};

/// The Markdown extensions the rendering writes.
pub(super) fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// The blocks of a first document `markdown` reads as, or `None` when it
/// holds something the core does not write from Markdown or an `ncdb:`
/// link that is no mention's form, such as one without both ids, so that
/// a malformed mention is refused instead of written as a plain link.
pub(super) fn parse_first(markdown: &str, nodes: &BTreeSet<String>) -> Option<Vec<Block>> {
    read(markdown, &[], nodes).and_then(|read| read.ncdb.is_empty().then_some(read.blocks))
}

/// What Markdown reads as: its blocks, and the destination of each
/// `ncdb:` link in it that is no mention's form, which an edit refuses
/// where the quote does not hold it.
pub(super) struct Read {
    pub(super) blocks: Vec<Block>,
    pub(super) ncdb: Vec<String>,
    /// Where each atom of the blocks starts in the Markdown, in document
    /// order: the atoms of a whole-block tag as one.
    pub(super) offsets: Vec<usize>,
}

/// What `markdown` reads as, each sentinel in it the next of the kept tags
/// `units`, or `None` when it holds something the core does not write from
/// Markdown, or not one sentinel for each tag. `nodes` are the node names
/// the field's vocabulary declares.
pub(super) fn read(markdown: &str, units: &[Unit], nodes: &BTreeSet<String>) -> Option<Read> {
    let mut reader = Reader {
        nodes,
        tag: None,
        html: None,
        refused: false,
        frames: vec![Frame::blocks("doc", BTreeMap::new())],
        marks: Vec::new(),
        links: Vec::new(),
        header: false,
        ncdb: Vec::new(),
        image: None,
        units: units.to_vec(),
        next: 0,
        offsets: Vec::new(),
        here: 0,
    };
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        reader.here = range.start;
        reader.event(event, &markdown[range.clone()], range)?;
    }
    reader.close_implicit();
    if reader.next != units.len() || reader.refused || reader.tag.is_some() {
        return None;
    }
    let root = reader.frames.pop()?;
    match (reader.frames.is_empty(), root.kind) {
        (true, Kind::Blocks(blocks)) => Some(Read {
            blocks,
            ncdb: reader.ncdb,
            offsets: reader.offsets,
        }),
        _ => None,
    }
}

struct Frame {
    name: String,
    attrs: BTreeMap<&'static str, String>,
    kind: Kind,
}

enum Kind {
    Blocks(Vec<Block>),
    /// Inline content; `implicit` when no paragraph tag opened it, as in a
    /// tight list item or a table cell.
    Inline {
        atoms: Vec<Atom>,
        implicit: bool,
    },
}

impl Frame {
    fn blocks(name: &str, attrs: BTreeMap<&'static str, String>) -> Frame {
        Frame {
            name: name.to_owned(),
            attrs,
            kind: Kind::Blocks(Vec::new()),
        }
    }

    fn inline(name: &str, attrs: BTreeMap<&'static str, String>, implicit: bool) -> Frame {
        Frame {
            name: name.to_owned(),
            attrs,
            kind: Kind::Inline {
                atoms: Vec::new(),
                implicit,
            },
        }
    }

    fn block(self) -> Block {
        let content = match self.kind {
            Kind::Blocks(blocks) => Content::Blocks(blocks),
            Kind::Inline { atoms, .. } => Content::Inline(atoms),
        };
        Block {
            name: self.name,
            attrs: self.attrs,
            content,
        }
    }
}

struct Reader<'a> {
    /// The node names the field's vocabulary declares.
    nodes: &'a BTreeSet<String>,
    /// The name of an empty block tag opened inline and not closed yet.
    tag: Option<String>,
    /// The text of the HTML block being read.
    html: Option<String>,
    /// Whether a node of an empty block tag stands where no block may.
    refused: bool,
    frames: Vec<Frame>,
    marks: Vec<Mark>,
    /// For each open link, its destination and where its text starts.
    links: Vec<(String, usize)>,
    header: bool,
    /// The destinations of the `ncdb:` links that read as no mention.
    ncdb: Vec<String>,
    /// The embed being read, its object, field and alt text so far: an
    /// image of an object's file field (RFC 0022, "Images in rich text").
    image: Option<([String; 3], String)>,
    /// The kept tags, and how many of them the sentinels read so far.
    units: Vec<Unit>,
    next: usize,
    /// Where each atom read so far starts in the Markdown.
    offsets: Vec<usize>,
    /// Where the next atom starts.
    here: usize,
}

/// Where each character of `text` starts, when `source`, which starts at
/// `start`, holds it as it is; otherwise where `source` starts.
fn places(text: &str, source: &str, start: usize) -> Vec<usize> {
    let at = source.find(text).map(|at| start + at);
    text.char_indices()
        .map(|(k, _)| at.map_or(start, |at| at + k))
        .collect()
}

impl Reader<'_> {
    fn event(&mut self, event: Event<'_>, source: &str, range: Range<usize>) -> Option<()> {
        // An empty block tag holds nothing between its two tags.
        if self.tag.is_some() && !matches!(event, Event::InlineHtml(_)) {
            return None;
        }
        // An embed's alt text is plain text: escaped punctuation reads as
        // text, and anything else in it, such as emphasis, is refused.
        if let Some((names, alt)) = &mut self.image {
            match event {
                Event::Text(text) if !text.contains(SENTINEL) => alt.push_str(&text),
                Event::End(TagEnd::Image) => {
                    let [space, id, field] = names.clone();
                    let alt = std::mem::take(alt);
                    self.image = None;
                    let attrs = BTreeMap::from([
                        ("space", space),
                        ("id", id),
                        ("field", field),
                        ("alt", alt),
                    ]);
                    self.push_atom(Atom::Node(leaf("ncFile", attrs)));
                }
                _ => return None,
            }
            return Some(());
        }
        match event {
            Event::InlineHtml(html) => self.inline_html(&html)?,
            Event::Html(html) => self.html.as_mut()?.push_str(&html),
            Event::Start(tag) => self.start(tag)?,
            Event::End(tag) => self.end(tag)?,
            Event::Text(text) => {
                let code = self.top().name == "codeBlock";
                if code && text.contains(SENTINEL) {
                    return None;
                }
                let marks = if code { Vec::new() } else { self.marks.clone() };
                let at = places(&text, source, range.start);
                for (c, at) in text.chars().zip(at) {
                    self.here = at;
                    match c {
                        SENTINEL => self.kept()?,
                        c => self.push_atom(Atom::Char(c, marks.iter().cloned().collect())),
                    }
                }
            }
            Event::Code(text) if text.contains(SENTINEL) => return None,
            Event::Code(text) => {
                let mut marks: super::view::Marks = self.marks.iter().cloned().collect();
                marks.insert(Mark::Code);
                let at = places(&text, source, range.start);
                for (c, at) in text.chars().zip(at) {
                    self.here = at;
                    self.push_atom(Atom::Char(c, marks.clone()));
                }
            }
            Event::SoftBreak => {
                let marks = self.marks.iter().cloned().collect();
                self.push_atom(Atom::Char(' ', marks));
            }
            Event::HardBreak => self.push_atom(Atom::Node(leaf("hardBreak", BTreeMap::new()))),
            Event::Rule => self.push_block(leaf("horizontalRule", BTreeMap::new())),
            Event::TaskListMarker(checked) => {
                let item = self
                    .frames
                    .iter_mut()
                    .rev()
                    .find(|f| f.name == "listItem")?;
                item.name = "taskItem".to_owned();
                item.attrs.insert("checked", checked.to_string());
            }
            _ => return None,
        }
        Some(())
    }

    fn start(&mut self, tag: Tag<'_>) -> Option<()> {
        let none = BTreeMap::new;
        match tag {
            Tag::Paragraph => self.open(Frame::inline("paragraph", none(), false)),
            Tag::Heading { level, .. } => {
                let attrs = BTreeMap::from([("level", (level as u8).to_string())]);
                self.open(Frame::inline("heading", attrs, false));
            }
            Tag::CodeBlock(kind) => {
                let mut attrs = none();
                if let CodeBlockKind::Fenced(language) = kind
                    && !language.is_empty()
                {
                    attrs.insert("language", language.to_string());
                }
                self.open(Frame::inline("codeBlock", attrs, false));
            }
            Tag::BlockQuote(None) => self.open(Frame::blocks("blockquote", none())),
            Tag::List(None) => self.open(Frame::blocks("bulletList", none())),
            Tag::List(Some(start)) => {
                let attrs = BTreeMap::from([("start", start.to_string())]);
                self.open(Frame::blocks("orderedList", attrs));
            }
            Tag::Item => self.open(Frame::blocks("listItem", none())),
            Tag::Table(_) => self.open(Frame::blocks("table", none())),
            Tag::TableHead => {
                self.header = true;
                self.open(Frame::blocks("tableRow", none()));
            }
            Tag::TableRow => self.open(Frame::blocks("tableRow", none())),
            Tag::TableCell => {
                let name = if self.header {
                    "tableHeader"
                } else {
                    "tableCell"
                };
                self.open(Frame::blocks(name, none()));
                self.frames.push(Frame::inline("paragraph", none(), true));
            }
            Tag::HtmlBlock => self.html = Some(String::new()),
            Tag::Emphasis => self.marks.push(Mark::Italic),
            Tag::Strong => self.marks.push(Mark::Bold),
            Tag::Strikethrough => self.marks.push(Mark::Strike),
            Tag::Image { dest_url, .. } => self.image = Some((embed(&dest_url)?, String::new())),
            Tag::Link { dest_url, .. } => {
                let at = match &self.top().kind {
                    Kind::Inline { atoms, .. } => atoms.len(),
                    Kind::Blocks(_) => 0,
                };
                self.links.push((dest_url.to_string(), at));
                self.marks.push(Mark::Link(dest_url.to_string()));
            }
            _ => return None,
        }
        Some(())
    }

    fn end(&mut self, tag: TagEnd) -> Option<()> {
        match tag {
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.marks.pop()?;
            }
            TagEnd::Link => {
                self.marks.pop()?;
                let (href, at) = self.links.pop()?;
                if !self.mention(&href, at) && is_ncdb(&href) {
                    self.ncdb.push(href);
                }
            }
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock => {
                let mut frame = self.frames.pop()?;
                // A fenced code block's text ends with the line break
                // before its closing fence.
                if frame.name == "codeBlock"
                    && let Kind::Inline { atoms, .. } = &mut frame.kind
                    && matches!(atoms.last(), Some(Atom::Char('\n', _)))
                {
                    atoms.pop();
                    self.offsets.pop();
                }
                self.push_block(frame.block());
            }
            TagEnd::HtmlBlock => {
                let html = self.html.take()?;
                let name = empty_tag(html.trim()).filter(|name| writable(name, self.nodes))?;
                self.push_block(leaf(name, BTreeMap::new()));
            }
            TagEnd::TableHead => {
                self.header = false;
                self.close()?;
            }
            TagEnd::BlockQuote(_)
            | TagEnd::Item
            | TagEnd::Table
            | TagEnd::TableRow
            | TagEnd::TableCell => self.close()?,
            TagEnd::List(_) => {
                self.close_implicit();
                let mut frame = self.frames.pop()?;
                if frame.name == "bulletList"
                    && let Kind::Blocks(items) = &frame.kind
                    && items.iter().any(|item| item.name == "taskItem")
                {
                    frame.name = "taskList".to_owned();
                }
                self.push_block(frame.block());
            }
            _ => return None,
        }
        Some(())
    }

    /// A link whose text is `@` alone and whose destination is
    /// `ncdb:<space id>/<object id>`, its scheme in any case, reads as a
    /// mention; whether it did.
    fn mention(&mut self, href: &str, at: usize) -> bool {
        let Some((space, id)) = is_ncdb(href)
            .then(|| &href[5..])
            .and_then(|ids| ids.split_once('/'))
        else {
            return false;
        };
        if !(is_id(space) && is_id(id)) {
            return false;
        }
        let Kind::Inline { atoms, .. } = &mut self.frames.last_mut().expect("the root").kind else {
            return false;
        };
        if atoms.len() == at + 1 && matches!(atoms[at], Atom::Char('@', _)) {
            atoms[at] = Atom::Node(leaf(
                "mention",
                BTreeMap::from([("space", space.to_owned()), ("id", id.to_owned())]),
            ));
            return true;
        }
        false
    }

    /// The next kept tag: its atoms, or one atom that its paragraph
    /// turns into the tag's block.
    fn kept(&mut self) -> Option<()> {
        let k = self.next;
        let n = match self.units.get(k)? {
            Unit::Inline(n) => *n,
            Unit::Block => 1,
        };
        self.next += 1;
        for _ in 0..n {
            self.push_atom(Atom::Kept(k));
        }
        Some(())
    }

    fn top(&self) -> &Frame {
        self.frames.last().expect("the root frame stays")
    }

    /// Opens a block: inline content that no tag opened ends first.
    fn open(&mut self, frame: Frame) {
        self.close_implicit();
        self.frames.push(frame);
    }

    /// Closes the block on top, after inline content that no tag opened.
    fn close(&mut self) -> Option<()> {
        self.close_implicit();
        if self.frames.len() < 2 {
            return None;
        }
        let frame = self.frames.pop()?;
        self.push_block(frame.block());
        Some(())
    }

    fn close_implicit(&mut self) {
        if let Some(Frame {
            kind: Kind::Inline { implicit: true, .. },
            ..
        }) = self.frames.last()
        {
            let frame = self.frames.pop().expect("the frame just seen");
            self.push_block(frame.block());
        }
    }

    fn push_block(&mut self, block: Block) {
        self.close_implicit();
        let block = self.kept_block(block);
        let block = self.node_block(block);
        let top = self.frames.last_mut().expect("the root frame stays");
        let drops = drops_empty(&top.name);
        match &mut top.kind {
            Kind::Blocks(blocks) => {
                if !(drops && block.invisible()) {
                    blocks.push(block);
                }
            }
            // A block inside inline content: no rendering writes one.
            Kind::Inline { atoms, .. } => {
                atoms.push(Atom::Opaque);
                self.offsets.push(self.here);
            }
        }
    }

    /// Adds inline content, opening a paragraph where blocks stand.
    fn push_atom(&mut self, atom: Atom) {
        if matches!(self.top().kind, Kind::Blocks(_)) {
            self.frames
                .push(Frame::inline("paragraph", BTreeMap::new(), true));
        }
        if let Kind::Inline { atoms, .. } = &mut self.frames.last_mut().expect("a frame").kind {
            atoms.push(atom);
            self.offsets.push(self.here);
        }
    }
}

/// Whether `href` is of the scheme `ncdb`, in any case, as URL schemes are
/// (NOC-612).
fn is_ncdb(href: &str) -> bool {
    href.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("ncdb:"))
}

impl Reader<'_> {
    /// An inline HTML tag: the opening or the closing tag of an empty
    /// block tag of a declared name; anything else is refused.
    fn inline_html(&mut self, html: &str) -> Option<()> {
        match self.tag.take() {
            None => {
                let name = html.strip_prefix('<')?.strip_suffix('>')?;
                if !(is_name(name) && writable(name, self.nodes)) {
                    return None;
                }
                self.tag = Some(name.to_owned());
            }
            Some(name) => {
                if html != format!("</{name}>") {
                    return None;
                }
                self.push_atom(Atom::Node(leaf(&name, BTreeMap::new())));
            }
        }
        Some(())
    }

    /// A paragraph that holds only the node of an empty block tag reads as
    /// that node, except in a table cell, whose paragraph reads on one
    /// line; such a node anywhere else is refused.
    fn node_block(&mut self, block: Block) -> Block {
        let Content::Inline(atoms) = &block.content else {
            return block;
        };
        let tag = |atom: &Atom| matches!(atom, Atom::Node(node) if !is_inline_node(&node.name));
        if !atoms.iter().any(tag) {
            return block;
        }
        let cell = matches!(self.top().name.as_str(), "tableCell" | "tableHeader");
        if block.name == "paragraph"
            && !cell
            && let [Atom::Node(node)] = atoms.as_slice()
        {
            // The node holds no atom: the paragraph's one atom goes.
            self.offsets.pop();
            return node.clone();
        }
        self.refused = true;
        block
    }

    /// A paragraph that holds only a kept tag that is a whole block reads
    /// as that block.
    fn kept_block(&self, block: Block) -> Block {
        if block.name == "paragraph"
            && let Content::Inline(atoms) = &block.content
            && let [Atom::Kept(k)] = atoms.as_slice()
            && self.units.get(*k) == Some(&Unit::Block)
        {
            return Block {
                name: String::new(),
                attrs: BTreeMap::new(),
                content: Content::Kept(*k),
            };
        }
        block
    }
}

/// The name of `element` when it is an empty tag, `<name></name>`.
pub(super) fn empty_tag(element: &str) -> Option<&str> {
    let rest = element.strip_prefix('<')?;
    let end = rest.find('>')?;
    let name = &rest[..end];
    (is_name(name) && rest[end..] == format!("></{name}>")).then_some(name)
}

/// Whether `name` is a tag name as CommonMark reads one: an ASCII letter,
/// then ASCII letters, digits and hyphens.
pub(super) fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether a node of `name` is one the Markdown writes inline.
fn is_inline_node(name: &str) -> bool {
    matches!(name, "hardBreak" | "mention" | "ncFile")
}

/// The space id, object id and field an image's destination names, when it
/// is `ncdb:<space id>/<object id>/<field>`, its scheme in any case.
fn embed(href: &str) -> Option<[String; 3]> {
    if !is_ncdb(href) {
        return None;
    }
    let mut names = href[5..].split('/');
    let (space, id, field) = (names.next()?, names.next()?, names.next()?);
    if names.next().is_some() || !(is_id(space) && is_id(id)) {
        return None;
    }
    crate::rich_text::read::embed::is_field(field)
        .then(|| [space.to_owned(), id.to_owned(), field.to_owned()])
}

fn leaf(name: &str, attrs: BTreeMap<&'static str, String>) -> Block {
    Block {
        name: name.to_owned(),
        attrs,
        content: Content::Leaf,
    }
}
