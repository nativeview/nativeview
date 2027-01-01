//! A page rendered in the light appearance with the rules of the dark one, against the page rendered
//! in the dark appearance. Both come from the server and run no script: every node has to compute to
//! the same, narrow and wide, under the pointer and with the focus.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use nativeview_backend_web::ssr_variants::{ssr_style_overrides, write_scoped_overrides};
use nativeview_backend_web::{ResolvedNodeStyle, WebBackend, WebTableSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, RowPatch, RowPatchView, TableSlot};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, ContainerType, DebugId, Interaction, Layout, Responsive, TextContent, Typography,
    Visual, register_core_tables,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::{Page, breathe, differences};

wasm_bindgen_test_configure!(run_in_browser);

/// A module with a color in the style attribute, one in a class and one in the base layer, each in
/// the appearances whose name `slot` has.
struct Tint;

impl WebTableSystem for Tint {
    fn slot(&self) -> TableSlot {
        DebugId::slot()
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if let Some(color) = tint(store, node, "inline:") {
            out.push_str(&format!("--tint:{color};"));
        }
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _: Option<&str>, out: &mut ResolvedNodeStyle) {
        if let Some(color) = tint(store, node, "class:") {
            out.push_hashed_class_rule("nv-tint-", format!("accent-color:{color};"));
        }
        if let Some(color) = tint(store, node, "base:") {
            out.push_hashed_base_class_rule("nv-tint-b-", format!("background-color:{color};caret-color:{color};"));
        }
        if let Some(color) = tint(store, node, "supports:") {
            let class = format!("nv-tint-s{}", &color[1..]);
            out.push_supports_class_rule(class, "(color:red)", format!("background-color:{color};"));
        }
    }
}

fn tint<'a>(store: &'a NodeStore, node: NodeId, kind: &str) -> Option<&'a str> {
    store.try_row::<DebugId>(node)?.slot().split(' ').find_map(|part| part.strip_prefix(kind))
}

const GREY: Rgba = Rgba::rgb(100, 100, 100);
const INK: Rgba = Rgba::rgb(10, 20, 30);
const SNOW: Rgba = Rgba::rgb(240, 250, 255);
const RED: Rgba = Rgba::rgb(200, 0, 0);
const PINK: Rgba = Rgba::rgb(255, 150, 150);

fn both(mut one: RowPatch, other: RowPatch) -> RowPatch {
    one.merge(&other);
    one
}

/// The same tree in either appearance. Returns what each node is about.
fn page(dark: bool) -> (NodeStore, ChangeSet, Vec<(&'static str, NodeId)>) {
    let by = |light: Rgba, other: Rgba| if dark { other } else { light };
    let ink = || by(INK, SNOW);
    let narrow = || MediaQuery::max_width(700);
    let wide = || MediaQuery::min_width(900);
    let text = |color| RowPatch::new().with(Typography::COLOR, color);
    let fill = |color| RowPatch::new().with(Visual::BACKGROUND, color);
    let line = |color| {
        RowPatch::new()
            .with(Visual::BORDER_WIDTH, 2.0)
            .with(Visual::BORDER_STYLE, BorderStyle::Solid)
            .with(Visual::BORDER_COLOR, color)
    };
    let outline = |color| {
        RowPatch::new()
            .with(Visual::OUTLINE_WIDTH, 2.0)
            .with(Visual::OUTLINE_STYLE, BorderStyle::Solid)
            .with(Visual::OUTLINE_COLOR, color)
    };
    let hover = |patch| StyleRule::state(InteractionState::HOVER, patch);
    let focus = |patch| StyleRule::state(InteractionState::FOCUS_VISIBLE, patch);
    let container = |patch| StyleRule::container(ContainerQuery::min_width(600), patch);
    let media = StyleRule::media;
    let only = |here: bool, rules: Vec<StyleRule>| if here { rules } else { Vec::new() };
    let none = RowPatch::new;

    let mut cases: Vec<(&'static str, RowPatch, Vec<StyleRule>)> = vec![
        ("nothing changes", text(GREY), vec![media(narrow(), text(RED))]),
        ("base", both(text(ink()), fill(by(SNOW, INK))), vec![]),
        ("media", text(GREY), vec![media(narrow(), text(ink()))]),
        ("media, other base", text(by(GREY, PINK)), vec![media(narrow(), text(ink()))]),
        ("media stays, other base", text(ink()), vec![media(narrow(), text(RED))]),
        ("container", text(GREY), vec![container(text(ink()))]),
        ("container, other base", text(by(GREY, PINK)), vec![container(text(ink()))]),
        ("hover", text(GREY), vec![hover(text(ink()))]),
        ("hover, other base", text(by(GREY, PINK)), vec![hover(text(ink()))]),
        ("hover stays, other base", text(ink()), vec![hover(text(RED))]),
        ("focus", text(GREY), vec![focus(outline(ink()))]),
        ("focus, other base", text(ink()), vec![focus(outline(by(RED, PINK)))]),
        ("one light hover class, dark snow", fill(GREY), vec![hover(fill(by(RED, SNOW)))]),
        ("one light hover class, dark pink", fill(GREY), vec![hover(fill(by(RED, PINK)))]),
        ("one light hover class, dark the same", fill(GREY), vec![hover(fill(RED))]),
        (
            "the later of two media rules wins",
            text(GREY),
            vec![media(MediaQuery::max_width(1300), text(by(RED, PINK))), media(narrow(), text(INK))],
        ),
        (
            "the later of two media rules only in light",
            text(GREY),
            [
                vec![media(MediaQuery::max_width(1300), text(by(RED, PINK)))],
                only(!dark, vec![media(narrow(), text(INK))]),
            ]
            .concat(),
        ),
        ("media, container and hover", text(ink()), vec![
            media(wide(), text(by(RED, PINK))),
            container(text(by(GREY, SNOW))),
            hover(text(ink())),
        ]),
        ("hover only in dark", text(GREY), only(dark, vec![hover(text(RED))])),
        ("hover only in light", text(ink()), only(!dark, vec![hover(text(RED))])),
        ("media only in dark", text(ink()), [
            only(dark, vec![media(wide(), fill(PINK))]),
            vec![media(narrow(), fill(ink()))],
        ]
        .concat()),
        ("media with more in dark", text(GREY), vec![media(narrow(), if dark {
            text(SNOW)
        } else {
            both(text(INK), fill(RED))
        })]),
        ("line in a rule", none(), vec![media(narrow(), line(ink())), hover(line(by(RED, PINK)))]),
        ("line of the node and of a rule", line(by(GREY, PINK)), vec![
            media(wide(), line(ink())),
            focus(RowPatch::new().with(Visual::BORDER_COLOR, by(RED, SNOW))),
        ]),
        ("line only in light", if dark { none() } else { line(RED) }, vec![media(wide(), line(ink()))]),
        ("group", text(GREY), vec![StyleRule::state(InteractionState::GROUP_HOVER, text(ink()))]),
        ("dark background only in light", if dark { none() } else { fill(INK) }, vec![]),
        ("background only in dark", if dark { fill(INK) } else { none() }, vec![]),
    ];
    for name in [
        "gradient",
        "inline:",
        "inline: only in dark",
        "class:",
        "class: only in light",
        "base:",
        "base: under a background",
        "supports:",
        "supports: only in light, with a line in a rule",
    ] {
        let base = if name.contains("background") { fill(ink()) } else { none() };
        let rules = only(name.contains("rule"), vec![media(narrow(), line(ink()))]);
        cases.push((name, base, rules));
    }

    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    let outer = tx.create();
    tx.edit::<Layout>(outer).container_type(ContainerType::InlineSize);
    tx.edit::<Interaction>(outer).is_group(true);
    let mut nodes = vec![("outer", outer)];
    for (name, base, rules) in cases {
        let id = tx.create();
        tx.edit::<TextContent>(id).text("text");
        let words = patch_fields::patch_words(&base);
        tx.apply_row_patch(id, RowPatchView::from_words(&words).expect("a patch"));
        if !rules.is_empty() {
            tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(rules)));
        }
        if let Some((kind, _)) = name.split_once(':') {
            let here = match name.rsplit_once("only in ") {
                Some((_, look)) => look.starts_with("dark") == dark,
                None => true,
            };
            if here {
                tx.edit::<DebugId>(id).slot(format!("{kind}:{}", if dark { "#ffeedd" } else { "#112233" }).as_str());
            }
        }
        if name == "gradient" {
            let stops = [GradientStop::new(0.0, ink().into()), GradientStop::new(1.0, GREY.into())];
            let gradient = BackgroundFillRes(BackgroundFill::linear(45.0, stops));
            tx.edit::<Visual>(id).background_fill(Some(&gradient));
        }
        nodes.push((name, id));
    }
    let children: Vec<NodeId> = nodes[1..].iter().map(|(_, id)| *id).collect();
    tx.set_children(outer, &children);
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.commit_into(&mut changes);
    (store, changes, nodes)
}

fn backend() -> WebBackend {
    let mut web = WebBackend::new();
    web.table_registry_mut().register(Tint);
    web
}

/// The document with attributes for the states, which a script cannot switch on.
fn document(web: &WebBackend, store: &NodeStore, head: &str) -> String {
    let html = web.render_ssr_document(store, &Default::default()) + "<style>" + head + "</style>";
    html.replace("(hover:hover)", "(min-width:1px)")
        .replace(":focus-visible", "[data-focus]")
        .replace(":hover", "[data-hover]")
        .replacen("<html", "<html data-look=\"dark\"", 1)
}

#[wasm_bindgen_test]
async fn the_rules_of_a_variant_make_the_page_look_like_the_variant() {
    register_core_tables();
    patch_fields::mark_all_used();
    let (light, _, nodes) = page(false);
    let (dark, _, _) = page(true);
    let web = backend();
    let rules = ssr_style_overrides(&light, &dark, web.table_registry()).expect("the same tree");
    let mut css = String::new();
    write_scoped_overrides(&rules, "[data-look=\"dark\"]", &mut css);
    let other_look = css.replace("data-look", "data-other-look");

    let over = Page::from_html(&document(&web, &light, &css), backend());
    let plain = Page::from_html(&document(&web, &light, &other_look), backend());
    let own = Page::from_html(&document(&web, &light, ""), backend());
    let goal = Page::from_html(&document(&web, &dark, ""), backend());
    let (mut wrong, mut changed) = (Vec::new(), 0);
    for width in [400, 1280] {
        for state in ["", "data-hover", "data-focus"] {
            for page in [&over, &plain, &own, &goal] {
                page.resize(width);
            }
            for &(name, id) in &nodes {
                breathe().await;
                let [a, b, c, d] = [&over, &goal, &plain, &own].map(|page| {
                    let element = page.element(id);
                    for old in ["data-hover", "data-focus"] {
                        element.remove_attribute(old).expect("an attribute");
                    }
                    if !state.is_empty() {
                        element.set_attribute(state, "").expect("an attribute");
                    }
                    element
                });
                for line in differences(&[""], &a, &b) {
                    wrong.push(format!("{name}, {width}px {state}: {line}"));
                }
                assert!(differences(&[""], &c, &d).is_empty(), "{name}: rules of another look");
                changed += usize::from(!differences(&[""], &a, &d).is_empty());
            }
        }
    }
    assert!(changed > 100, "the appearances look the same: {changed}");
    assert!(wrong.is_empty(), "{} differences\n{}\n{css}", wrong.len(), wrong.join("\n"));
}
