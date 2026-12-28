//! A first document from Markdown (RFC 0013, "The first content"): the
//! Markdown read back as blocks with the parser of the anchored edits, the
//! same reading an edit's replacement gets, and the blocks written into an
//! empty document under one client id, as one Yjs update.

use std::collections::BTreeSet;

use pulldown_cmark::{Event, Parser, Tag};
use yrs::{ClientID, Doc, OffsetKind, Options, Transact};

use super::super::document::ROOT;
use super::diff::write_blocks;
use super::parse::{empty_tag, is_name, options, parse_first};
use super::view::writable;

/// The document `markdown` reads as, written into an empty document under
/// the client id `client`, as one Yjs update in encoding v1, for a field
/// whose vocabulary declares no node: [`from_markdown_with`] with none.
pub fn from_markdown(markdown: &str, client: u64) -> Option<Vec<u8>> {
    from_markdown_with(markdown, &BTreeSet::new(), client)
}

/// The document `markdown` reads as, written into an empty document under
/// the client id `client`, as one Yjs update in encoding v1, where `nodes`
/// are the node names the field's vocabulary declares; `None` when
/// the Markdown holds something the core does not write from Markdown,
/// such as HTML other than an empty block tag of a name `nodes` declares,
/// an image or an `ncdb:` link that is no mention's form
/// `[@](ncdb:<space id>/<object id>)`. The caller writes it as an
/// operation 5 into a field that holds no content.
pub fn from_markdown_with(
    markdown: &str,
    nodes: &BTreeSet<String>,
    client: u64,
) -> Option<Vec<u8>> {
    let blocks = parse_first(markdown, nodes)?;
    let doc = Doc::with_options(Options {
        client_id: ClientID::new(client),
        offset_kind: OffsetKind::Utf16,
        ..Options::default()
    });
    let root = doc.get_or_insert_xml_fragment(ROOT);
    let mut txn = doc.transact_mut();
    write_blocks(&mut txn, &root, 0, &blocks).ok()?;
    Some(txn.encode_update_v1())
}

/// HTML in Markdown that a first document does not write: what it is and
/// the line it starts on, counted from 1, so that a refusal names what
/// does not fit without quoting the text (NOC-1053).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Html {
    /// Whether it is an HTML comment, `<!-- … -->`, rather than a tag.
    pub comment: bool,
    /// The line it starts on, counted from 1.
    pub line: usize,
}

/// The first HTML in `markdown` that [`from_markdown_with`] does not write
/// for a field whose vocabulary declares `nodes`: any HTML but an empty
/// tag of a declared name, `<name></name>`. `None` when it holds no such
/// HTML, also when it is refused for another reason, such as an image.
pub fn refused_html(markdown: &str, nodes: &BTreeSet<String>) -> Option<Html> {
    let at = |start: usize, html: &str| Html {
        comment: html.trim_start().starts_with("<!--"),
        line: markdown[..start].matches('\n').count() + 1,
    };
    let declared = |name: &str| is_name(name) && writable(name, nodes);
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::HtmlBlock) => {
                let html = &markdown[range.clone()];
                if !empty_tag(html.trim()).is_some_and(declared) {
                    return Some(at(range.start, html));
                }
            }
            Event::InlineHtml(html) => {
                let name = html
                    .strip_prefix("</")
                    .or_else(|| html.strip_prefix('<'))
                    .and_then(|rest| rest.strip_suffix('>'));
                if !name.is_some_and(declared) {
                    return Some(at(range.start, &html));
                }
            }
            _ => {}
        }
    }
    None
}
