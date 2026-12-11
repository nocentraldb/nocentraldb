//! A node the field's vocabulary declares, written as its tag (RFC 0013,
//! "Parts outside the vocabulary"; NOC-902, NOC-903): a replacement may
//! add, move or drop an empty block tag in the form the rendering writes
//! for a node without content or attributes, `<name></name>`, when the
//! vocabulary declares its name. A tag of a name it does not declare, an
//! inline tag, and a tag with attributes or content stay refused with
//! `editNotSupported`.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::anchor::{Anchored, Error};

use crate::doc::{N, el, p, s, t};
use crate::support::{Agent, Field, append, holds, replace};

const RULES: &str = "<ownerRules></ownerRules>";

fn rules() -> N {
    el("ownerRules", &[], vec![])
}

/// An agent whose field's vocabulary declares `names`.
fn agent(names: &[&str]) -> Agent {
    let mut agent = Agent::new();
    agent.nodes = names.iter().map(|name| (*name).to_owned()).collect();
    agent
}

/// Reads `field`, makes `edits` at that version with the vocabulary
/// `names` and folds them: the Markdown after.
fn edited(field: &mut Field, names: &[&str], edits: &[Anchored]) -> Result<String, Error> {
    let mut agent = agent(names);
    let reading = agent.read(field);
    let written = agent.edit(&reading, edits)?;
    field.agent(&written);
    Ok(field.markdown())
}

/// How many elements named `name` the field's tree holds.
fn count(field: &Field, name: &str) -> usize {
    fn walk(data: &ncdb_plugin::Data, name: &str) -> usize {
        use ncdb_plugin::Data;
        match data {
            Data::Map(map) => {
                let own = matches!(map.get("type"), Some(Data::Text(t)) if t == name) as usize;
                own + map.values().map(|v| walk(v, name)).sum::<usize>()
            }
            Data::Array(items) => items.iter().map(|v| walk(v, name)).sum(),
            _ => 0,
        }
    }
    walk(&field.tree(), name)
}

fn intro_outro() -> Field {
    Field::new(vec![p(vec![t("Intro.")]), p(vec![t("Outro.")])])
}

#[test]
fn a_replacement_adds_a_declared_empty_block() {
    let mut field = intro_outro();
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace("Intro.", &format!("Intro.\n\n{RULES}"))]
        ),
        Ok(format!("Intro.\n\n{RULES}\n\nOutro."))
    );
    assert_eq!(count(&field, "ownerRules"), 1);
}

#[test]
fn an_append_and_an_insert_add_a_declared_empty_block() {
    let mut field = intro_outro();
    let mut agent = agent(&["ownerRules"]);
    let reading = agent.read(&field);
    let written = agent
        .edit(
            &reading,
            &[crate::support::after("Intro.", RULES), append(RULES)],
        )
        .unwrap();
    field.agent(&written);
    assert_eq!(
        field.markdown(),
        format!("Intro.\n\n{RULES}\n\nOutro.\n\n{RULES}")
    );
}

#[test]
fn a_replacement_drops_a_declared_empty_block() {
    let mut field = Field::new(vec![p(vec![t("Intro.")]), rules(), p(vec![t("Outro.")])]);
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace(
                &format!("Intro.\n\n{RULES}\n\nOutro."),
                "Intro.\n\nOutro."
            )]
        ),
        Ok("Intro.\n\nOutro.".to_owned())
    );
    assert_eq!(count(&field, "ownerRules"), 0);
}

#[test]
fn a_replacement_moves_a_declared_empty_block_past_a_kept_tag() {
    // The tag of an undeclared node stays where it is, and the declared
    // node moves past it: two tags that changed places, which an edit
    // could not do before.
    let rocket = "<emoji name=\"rocket\"></emoji>";
    let mut field = Field::new(vec![
        p(vec![t("Intro.")]),
        rules(),
        el("emoji", &[("name", s("rocket"))], vec![]),
        p(vec![t("Outro.")]),
    ]);
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace(
                &format!("Intro.\n\n{RULES}\n\n{rocket}\n\nOutro."),
                &format!("Intro.\n\n{rocket}\n\n{RULES}\n\nOutro.")
            )]
        ),
        Ok(format!("Intro.\n\n{rocket}\n\n{RULES}\n\nOutro."))
    );
    assert_eq!(count(&field, "ownerRules"), 1);
    assert!(holds(&field.tree(), "rocket"));
}

#[test]
fn a_declared_empty_block_kept_as_it_is_lets_the_text_beside_it_be_edited() {
    let mut field = Field::new(vec![p(vec![t("Intro.")]), rules(), p(vec![t("Outro.")])]);
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace(
                &format!("Intro.\n\n{RULES}\n\nOutro."),
                &format!("Intro, changed.\n\n{RULES}\n\nOutro.")
            )]
        ),
        Ok(format!("Intro, changed.\n\n{RULES}\n\nOutro."))
    );
}

#[test]
fn a_tag_the_vocabulary_does_not_declare_is_refused() {
    let mut field = intro_outro();
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace("Intro.", "Intro.\n\n<callout></callout>")]
        ),
        Err(Error::Unsupported { edit: 0 })
    );
    let mut field = Field::new(vec![p(vec![t("Intro.")]), rules(), p(vec![t("Outro.")])]);
    assert_eq!(
        edited(
            &mut field,
            &[],
            &[replace(
                &format!("Intro.\n\n{RULES}\n\nOutro."),
                "Intro.\n\nOutro."
            )]
        ),
        Err(Error::Unsupported { edit: 0 })
    );
    assert_eq!(field.markdown(), format!("Intro.\n\n{RULES}\n\nOutro."));
}

#[test]
fn an_inline_tag_or_a_tag_with_attributes_or_content_is_refused() {
    for replacement in [
        format!("Intro {RULES} here."),
        "Intro.\n\n<ownerRules tone=\"warn\"></ownerRules>".to_owned(),
        "Intro.\n\n<ownerRules>Careful.</ownerRules>".to_owned(),
        "Intro.\n\n<b>Bold.</b>".to_owned(),
    ] {
        let mut field = intro_outro();
        assert_eq!(
            edited(
                &mut field,
                &["ownerRules"],
                &[replace("Intro.", &replacement)]
            ),
            Err(Error::Unsupported { edit: 0 }),
            "{replacement}"
        );
        assert_eq!(field.markdown(), "Intro.\n\nOutro.");
    }
}

#[test]
fn a_declared_node_with_attributes_stays_a_kept_tag() {
    let tag = "<ownerRules tone=\"warn\"></ownerRules>";
    let mut field = Field::new(vec![
        p(vec![t("Intro.")]),
        el("ownerRules", &[("tone", s("warn"))], vec![]),
        p(vec![t("Outro.")]),
    ]);
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace(
                &format!("Intro.\n\n{tag}\n\nOutro."),
                "Intro.\n\nOutro."
            )]
        ),
        Err(Error::Unsupported { edit: 0 })
    );
    assert_eq!(
        edited(
            &mut field,
            &["ownerRules"],
            &[replace(
                &format!("Intro.\n\n{tag}\n\nOutro."),
                &format!("Intro, changed.\n\n{tag}\n\nOutro.")
            )]
        ),
        Ok(format!("Intro, changed.\n\n{tag}\n\nOutro."))
    );
    assert!(holds(&field.tree(), "warn"));
}
