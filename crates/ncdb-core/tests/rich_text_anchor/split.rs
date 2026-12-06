//! A mention or hard break in the middle of a run of text (Carsten,
//! 2026-11-30, NOC-614, Q3 B): it splits the run, and the characters on
//! one side of it are deleted and written anew. The core splits only when
//! that side lies inside the quote, so it never rewrites what the agent
//! did not quote, and refuses the edit otherwise. When both sides lie
//! inside the quote, it rewrites the shorter one.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::rich_text::anchor::Error;
use ncdb_core::rich_text::update;

use crate::doc::{m, p, t};
use crate::rich_text_support::type_text;
use crate::support::{Agent, Edit, Field, edited, holds, replace};

const MENTION: &str = "[@](ncdb:0123456789abcdef0123456789abcdef/fedcba9876543210fedcba9876543210)";

/// Makes `edits` on a field that holds `Ask about it.`; the Markdown after
/// and how many characters the edit deleted.
fn ask(edits: &[Edit]) -> Result<(String, u64), Error> {
    let mut field = Field::new(vec![p(vec![t("Ask about it.")])]);
    let mut agent = Agent::new();
    let reading = agent.read(&field);
    let written = agent.edit(&reading, edits)?;
    let deleted = update::read(&written.update)
        .unwrap()
        .deletes
        .iter()
        .map(|range| range.len)
        .sum();
    field.agent(&written);
    Ok((field.markdown(), deleted))
}

#[test]
fn a_node_splits_a_run_and_rewrites_the_side_before_it_inside_the_quote() {
    // "Ask " lies inside the quote, " about it." does not.
    assert_eq!(
        ask(&[replace("Ask about", &format!("Ask {MENTION} about"))]),
        Ok((format!("Ask {MENTION} about it."), 4))
    );
}

#[test]
fn a_node_splits_a_run_and_rewrites_the_side_after_it_inside_the_quote() {
    // "about it." lies inside the quote, "Ask " does not.
    assert_eq!(
        ask(&[replace("about it.", &format!("{MENTION} about it."))]),
        Ok((format!("Ask {MENTION} about it."), 9))
    );
}

#[test]
fn when_both_sides_lie_inside_the_quote_the_shorter_one_is_rewritten() {
    assert_eq!(
        ask(&[replace(
            "Ask about it.",
            &format!("Ask {MENTION} about it.")
        )]),
        Ok((format!("Ask {MENTION} about it."), 4))
    );
}

#[test]
fn a_node_whose_sides_both_reach_outside_the_quote_is_refused() {
    let mut field = Field::new(vec![p(vec![t("Ask about it.")])]);
    assert_eq!(
        edited(&mut field, &[replace("about", &format!("{MENTION} about"))]),
        Err(Error::Unsupported { edit: 0 })
    );
    assert_eq!(field.markdown(), "Ask about it.");
}

#[test]
fn a_node_that_replaces_the_rest_of_a_run_rewrites_nothing() {
    // The characters after the node are the ones it replaces.
    assert_eq!(
        ask(&[replace("about it.", MENTION)]),
        Ok((format!("Ask {MENTION}"), 9))
    );
}

#[test]
fn a_hard_break_splits_a_run_as_a_mention_does() {
    let mut field = Field::new(vec![p(vec![t("One two three.")])]);
    assert_eq!(
        edited(&mut field, &[replace("One two", "One\\\ntwo")]),
        Ok("One\\\ntwo three.".to_owned())
    );
}

#[test]
fn two_nodes_in_one_run_each_split_it() {
    let mut field = Field::new(vec![p(vec![t("Ask about it.")])]);
    assert_eq!(
        edited(
            &mut field,
            &[replace(
                "Ask about it.",
                &format!("Ask {MENTION} and {MENTION} about it.")
            )]
        ),
        Ok(format!("Ask {MENTION} and {MENTION} about it."))
    );
}

#[test]
fn the_rewritten_side_keeps_its_marks_also_those_markdown_does_not_show() {
    let mut field = Field::new(vec![p(vec![
        m("Ask", &["bold", "underline"]),
        t(" about it."),
    ])]);
    assert_eq!(
        edited(
            &mut field,
            &[replace(
                "**Ask** about",
                &format!("**Ask** {MENTION} about")
            )]
        ),
        Ok(format!("**Ask** {MENTION} about it."))
    );
    assert!(holds(&field.tree(), "underline"));
}

#[test]
fn typing_on_the_side_that_stays_lands_where_it_was_typed() {
    // The person types at the end of the run while the agent rewrites
    // "Ask ": the keystrokes stay after "it.".
    let mut field = Field::new(vec![p(vec![t("Ask about it.")])]);
    let mut agent = Agent::new();
    let reading = agent.read(&field);
    let typed = type_text(&field.person, 0, 13, " Now.");
    field.person(typed);
    let written = agent
        .edit(
            &reading,
            &[replace("Ask about", &format!("Ask {MENTION} about"))],
        )
        .unwrap();
    field.agent(&written);
    assert_eq!(field.markdown(), format!("Ask {MENTION} about it. Now."));
}
