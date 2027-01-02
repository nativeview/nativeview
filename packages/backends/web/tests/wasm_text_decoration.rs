//! What Chrome computes for the lines of nested texts. How a line looks comes from the nearest node
//! that says so, as on native hosts, in the live page and in the page from the server.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Responsive, TextContent, TextDecoration, TextDecorationStyle, Typography, register_core_tables,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::Page;

wasm_bindgen_test_configure!(run_in_browser);

const RED: Rgba = Rgba::rgb(255, 0, 0);
const BLUE: Rgba = Rgba::rgb(0, 0, 255);
const LINE: TextDecoration = TextDecoration::UNDERLINE;

fn text(tx: &mut Transaction<'_>, parent: NodeId, content: &str) -> NodeId {
    let id = tx.create();
    tx.edit::<TextContent>(id).text(content);
    tx.append_child(parent, id);
    id
}

/// Checks `line color style thickness` of each node, in both pages.
fn check<const N: usize>(build: impl FnOnce(&mut Transaction<'_>) -> [(NodeId, &'static str); N]) {
    register_core_tables();
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    let expected = build(&mut tx);
    tx.commit_into(&mut changes);
    for (from, page) in [
        ("live", Page::live(&store, &changes)),
        ("server", Page::from_server(&store, &changes, "")),
    ] {
        for (id, want) in expected {
            let element = page.element(id);
            let window = element.owner_document().and_then(|d| d.default_view()).expect("a window");
            let style = window.get_computed_style(&element).expect("styles").expect("a style");
            let get = |name: &str| style.get_property_value(name).expect("a value");
            let line = get("text-decoration-line");
            let got = if line == "none" {
                line
            } else {
                ["color", "style", "thickness"]
                    .map(|part| get(&format!("text-decoration-{part}")))
                    .iter()
                    .fold(line, |all, part| all + " " + part)
            };
            assert_eq!(got, want, "{from}: {:?}", element.text_content());
        }
    }
}

#[wasm_bindgen_test]
fn a_line_looks_as_the_container_says() {
    check(|tx| {
        let outer = text(tx, NodeId::ROOT, "outer ");
        tx.edit::<Typography>(outer)
            .text_decoration_color(Some(RED))
            .text_decoration_style(TextDecorationStyle::Wavy)
            .text_decoration_thickness(Length::points(3.0));
        let plain = text(tx, outer, "plain ");
        let lined = text(tx, plain, "lined ");
        tx.edit::<Typography>(lined).text_decoration(LINE);
        let own = text(tx, plain, "own");
        tx.edit::<Typography>(own).text_decoration(LINE).text_decoration_color(Some(BLUE));
        let default = text(tx, NodeId::ROOT, "default");
        tx.edit::<Typography>(default).color(BLUE).text_decoration(LINE);
        [
            (outer, "none"),
            (plain, "none"),
            (lined, "underline rgb(255, 0, 0) wavy 3px"),
            (own, "underline rgb(0, 0, 255) wavy 3px"),
            (default, "underline rgb(0, 0, 255) solid auto"),
        ]
    });
}

/// `currentcolor` is that of the text which has the line, not that of the container which says so.
#[wasm_bindgen_test]
fn the_color_of_the_text_is_that_of_the_text_with_the_line() {
    check(|tx| {
        let outer = text(tx, NodeId::ROOT, "outer ");
        tx.edit::<Typography>(outer).color(RED).text_decoration_color(None);
        let lined = text(tx, outer, "lined");
        tx.edit::<Typography>(lined).color(BLUE).text_decoration(LINE);
        [(lined, "underline rgb(0, 0, 255) solid auto")]
    });
}

/// The line of a text runs on under a link in it. A link with a line of its own has a second one.
#[wasm_bindgen_test]
fn a_link_in_an_underlined_text() {
    check(|tx| {
        let outer = text(tx, NodeId::ROOT, "outer ");
        tx.edit::<Typography>(outer)
            .text_decoration(LINE)
            .text_decoration_color(Some(RED))
            .text_decoration_thickness(Length::points(1.0));
        let plain = text(tx, outer, "a link ");
        let lined = text(tx, outer, "a link with a line");
        tx.edit::<Typography>(lined)
            .text_decoration(LINE)
            .text_decoration_thickness(Length::points(4.0));
        [
            (outer, "underline rgb(255, 0, 0) solid 1px"),
            (plain, "none"),
            (lined, "underline rgb(255, 0, 0) solid 4px"),
        ]
    });
}

/// A rule can set the line, or only how it looks, on the text or on a container.
#[wasm_bindgen_test]
fn rules_set_lines_and_looks() {
    check(|tx| {
        let rule = |tx: &mut Transaction<'_>, id, patch: RowPatch| {
            let rules = StyleRules::new(vec![StyleRule::media(MediaQuery::min_width(1), patch)]);
            tx.edit::<Responsive>(id).style_rules(Some(&rules));
        };
        let outer = text(tx, NodeId::ROOT, "outer ");
        tx.edit::<Typography>(outer).text_decoration_color(Some(RED));
        rule(tx, outer, RowPatch::new().text_decoration_thickness(Length::points(2.0)));
        let by_rule = text(tx, outer, "line by a rule ");
        rule(tx, by_rule, RowPatch::new().text_decoration(LINE));
        let look = text(tx, outer, "look by a rule ");
        tx.edit::<Typography>(look).text_decoration(LINE);
        rule(tx, look, RowPatch::new().text_decoration_color(BLUE.into()));
        let gone = text(tx, outer, "no line by a rule");
        tx.edit::<Typography>(gone).text_decoration(LINE);
        rule(tx, gone, RowPatch::new().text_decoration(TextDecoration::empty()));
        [
            (by_rule, "underline rgb(255, 0, 0) solid 2px"),
            (look, "underline rgb(0, 0, 255) solid 2px"),
            (gone, "none"),
        ]
    });
}
