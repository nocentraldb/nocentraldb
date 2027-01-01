//! Files embedded in rich text (RFC 0022, "Images in rich text"; NOC-853,
//! part 3): an inline node named `ncFile` whose attributes `space` and `id`
//! name an object, as RFC 0009 writes ids, 32 lowercase hexadecimal digits
//! each, `field` its file field, and `alt` the text for a reader who cannot
//! see it. It reads as `![alt](ncdb:<space id>/<object id>/<field>)`, for
//! an image and for any other file alike: what the note shows of the file
//! is the app's. A node of that name without the three names reads as any
//! other node outside the vocabulary. It holds no reference and no key.

use ncdb_plugin::Data;

use super::node::Node;

/// Whether `text` is a field name an embed may name: ASCII letters, digits
/// and `_`, starting with a letter, as a model's field names are.
pub(crate) fn is_field(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `text` is an id as an embed names it: 32 lowercase hexadecimal
/// digits.
fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The Markdown form of `node`, when it is an embed with its three names.
pub(crate) fn markdown(node: &Node) -> Option<String> {
    let Node::Element { name, attrs, .. } = node else {
        return None;
    };
    if name != "ncFile" {
        return None;
    }
    let text = |key: &str| match attrs.get(key) {
        Some(Data::Text(text)) => Some(text.as_str()),
        _ => None,
    };
    let (space, id, field) = (text("space")?, text("id")?, text("field")?);
    if !(is_id(space) && is_id(id) && is_field(field)) {
        return None;
    }
    Some(format!(
        "![{}](ncdb:{space}/{id}/{field})",
        escaped(text("alt").unwrap_or(""))
    ))
}

/// The characters inline Markdown may read as more than text.
const SPECIAL: &str = "\\[]*_`<>&!~|";

/// `alt` with each character inline Markdown may read as more than text
/// escaped, so that it reads back as the same text and nothing else, and
/// stays readable for an agent. A line break writes as a space: an empty
/// line would end the paragraph, and one break a table row.
fn escaped(alt: &str) -> String {
    let mut out = String::with_capacity(alt.len());
    for c in alt.chars() {
        if matches!(c, '\n' | '\r') {
            out.push(' ');
            continue;
        }
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
