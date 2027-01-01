//! Where `write_scoped_overrides` puts what a variant changes: the layer, the conditions and the
//! weight of the changed rule. What the browser makes of it is in `tests/wasm_ssr_variants.rs`.

use nativeview_backend_web::ssr_variants::{ssr_style_overrides, write_scoped_overrides};
use nativeview_backend_web::{WebTableRegistry, WebTableSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, RowPatch, TableSlot, TextRes};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    DebugId, Responsive, TextOverflow, Typography, Visual, WhiteSpace,
};

const INK: Rgba = Rgba::rgb(0x11, 0x22, 0x33);
const SNOW: Rgba = Rgba::rgb(0xff, 0xee, 0xdd);
const RED: Rgba = Rgba::rgb(0xcc, 0, 0);

fn text(color: Rgba) -> RowPatch {
    RowPatch::new().with(Typography::COLOR, color)
}

/// A node per list of rules, all in the same color of their own.
fn tree(nodes: Vec<Vec<StyleRule>>) -> NodeStore {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ids: Vec<NodeId> = nodes.iter().map(|_| tx.create()).collect();
    tx.set_children(NodeId::ROOT, &ids);
    for (id, rules) in ids.into_iter().zip(nodes) {
        tx.edit::<Typography>(id).color(RED);
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(rules)));
    }
    tx.commit_into(&mut ChangeSet::default());
    store
}

/// The rules for `dark`, with `.c` and `[id]` for the names of classes and nodes.
fn css(light: Vec<Vec<StyleRule>>, dark: Vec<Vec<StyleRule>>) -> String {
    let rules = ssr_style_overrides(&tree(light), &tree(dark), &WebTableRegistry::new()).expect("the same tree");
    let mut css = String::new();
    write_scoped_overrides(&rules, "", &mut css);
    let (mut out, mut rest) = (String::new(), css.as_str());
    while let Some(at) = rest.find("html ") {
        let names = at + "html ".len();
        out.push_str(&rest[..names]);
        rest = &rest[names..];
        while let Some(name) = rest.strip_prefix(['.', '[']) {
            let node = rest.starts_with('[');
            out.push_str(if node { "[id]" } else { ".c" });
            let end = name.find(|c: char| if node { c == ']' } else { !c.is_alphanumeric() && c != '-' && c != '_' });
            rest = &name[end.expect("the end of a name") + usize::from(node)..];
        }
    }
    out + rest
}

fn hover(color: Rgba) -> StyleRule {
    StyleRule::state(InteractionState::HOVER, text(color))
}

#[test]
fn a_change_stays_in_the_layer_and_under_the_condition_of_its_rule() {
    let narrow = |color| StyleRule::media(MediaQuery::max_width(700), text(color));
    let container = |color| StyleRule::container(ContainerQuery::min_width(600), text(color));
    let focus = |color| StyleRule::state(InteractionState::FOCUS_VISIBLE, text(color));
    for (rule, expected) in [
        (&narrow as &dyn Fn(Rgba) -> StyleRule, "@layer nv-m{@media (width < 701px){html .c{color:#ffeedd;}}}"),
        (&container, "@layer nv-cq{@container (600px <= width){html .c{color:#ffeedd;}}}"),
        (&hover, "@layer nv-st3{@media (hover:hover){html .c:where(:hover){color:#ffeedd;}}}"),
        (&focus, "@layer nv-st5{html .c:where(:focus-visible){color:#ffeedd;}}"),
    ] {
        assert_eq!(css(vec![vec![rule(INK)]], vec![vec![rule(SNOW)]]), expected);
        assert_eq!(css(vec![vec![rule(INK)]], vec![vec![rule(INK)]]), "");
    }
}

#[test]
fn nodes_with_one_class_and_two_colors_in_the_variant_are_named_one_by_one() {
    let light = || vec![vec![hover(INK)], vec![hover(INK)], vec![hover(INK)]];
    let state = "@layer nv-st3{@media (hover:hover){";
    assert_eq!(
        css(light(), vec![vec![hover(SNOW)], vec![hover(RED)], vec![hover(SNOW)]]),
        format!("{state}html [id]:where(:hover){{color:#cc0000;}}html [id]:where(:hover),html [id]:where(:hover){{color:#ffeedd;}}}}}}"),
    );
    assert_eq!(
        css(light(), vec![vec![hover(SNOW)], vec![hover(SNOW)], vec![hover(SNOW)]]),
        format!("{state}html .c:where(:hover){{color:#ffeedd;}}}}}}"),
    );
    assert_eq!(
        css(light(), vec![vec![hover(SNOW)], vec![hover(INK)], vec![hover(INK)]]),
        format!("{state}html [id]:where(:hover){{color:#ffeedd;}}}}}}"),
        "the other nodes with the class do not change"
    );
}

#[test]
fn a_change_weighs_as_much_as_its_place_among_the_rules_of_the_node() {
    let rules = |one, two| {
        let media = |width, color| StyleRule::media(MediaQuery::max_width(width), text(color));
        vec![vec![media(900, one), media(700, two)]]
    };
    assert_eq!(
        css(rules(INK, INK), rules(SNOW, INK)),
        "@layer nv-m{@media (width < 901px){html .c{color:#ffeedd;}}}",
        "the second rule still wins"
    );
    assert_eq!(
        css(rules(INK, INK), rules(INK, SNOW)),
        "@layer nv-m{@media (width < 701px){html .c.c{color:#ffeedd;}}}",
    );
}

#[test]
fn a_rule_only_one_appearance_has_is_taken_back_or_added() {
    let narrow = || StyleRule::media(MediaQuery::max_width(700), text(INK));
    assert_eq!(
        css(vec![vec![hover(INK)]], vec![vec![]]),
        "@layer nv-st3{@media (hover:hover){html .c:where(:hover){color:revert-layer;}}}",
        "the color of the node shows again"
    );
    let state = "@layer nv-st3{@media (hover:hover){html [id][id]:where(:hover){color:#112233;}}}";
    assert_eq!(css(vec![vec![]], vec![vec![hover(INK)]]), state);
    assert_eq!(css(vec![vec![narrow()]], vec![vec![narrow(), hover(INK)]]), state, "the other layer stays");
}

#[test]
fn a_value_of_the_style_attribute_is_important() {
    struct Placeholder;
    impl WebTableSystem for Placeholder {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
            if let Some(row) = store.try_row::<DebugId>(node) {
                out.push_str(&format!("--one:1;--placeholder:{};", row.slot()));
            }
        }
    }
    let build = |color: &str| {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        tx.edit::<DebugId>(NodeId::ROOT).slot(color);
        tx.commit_into(&mut ChangeSet::default());
        store
    };
    let mut systems = WebTableRegistry::new();
    systems.register(Placeholder);
    let rules = ssr_style_overrides(&build("red"), &build("blue"), &systems).expect("the same tree");
    let mut css = String::new();
    write_scoped_overrides(&rules, "", &mut css);
    let id = NodeId::ROOT.raw();
    assert_eq!(css, format!("@layer nv-s{{html [data-nv-id=\"{id}\"]{{--placeholder:blue!important;}}}}"));
    assert_eq!(ssr_style_overrides(&build("red"), &build("red"), &systems), Ok(Vec::new()));
}

/// Only a node without a rule for it has its opacity in the `style` attribute, which hides every
/// class. The rules of the other appearance have to win over it, the one for the pointer too.
#[test]
fn a_value_that_moves_from_the_style_attribute_to_classes_stays_in_every_state() {
    let build = |rules: Vec<StyleRule>| {
        let mut store = tree(vec![rules]);
        let node = store.children(NodeId::ROOT)[0];
        let mut tx = store.tx();
        tx.edit::<Visual>(node).opacity(0.5);
        tx.commit_into(&mut ChangeSet::default());
        store
    };
    let opaque = StyleRule::state(InteractionState::HOVER, RowPatch::new().with(Visual::OPACITY, 1.0));
    let rules = ssr_style_overrides(&build(vec![]), &build(vec![opaque]), &WebTableRegistry::new());
    let of_attribute: Vec<_> = rules
        .expect("the same tree")
        .into_iter()
        .filter(|rule| rule.declarations.contains("!important"))
        .map(|rule| (rule.layer(), rule.selector.matches("[data-nv-id").count(), rule.declarations))
        .collect();
    // In one layer, because the first layer is the strongest for `!important`.
    assert_eq!(
        of_attribute,
        [
            ("nv-s", 1, "opacity:unset!important;".to_owned()),
            ("nv-s", 2, "opacity:0.5!important;".to_owned()),
            ("nv-s", 3, "opacity:1!important;".to_owned()),
        ]
    );
}

#[test]
fn overrides_are_escaped_like_the_stylesheet_of_the_page() {
    let build = |token: &'static str| {
        let mut store = tree(vec![vec![]]);
        let node = store.children(NodeId::ROOT)[0];
        let mut tx = store.tx();
        tx.edit::<Typography>(node)
            .max_lines(core::num::NonZeroU16::new(1))
            .white_space(WhiteSpace::NoWrap)
            .text_overflow(TextOverflow::Token)
            .text_overflow_token(Some(&TextRes::from(token)));
        tx.commit_into(&mut ChangeSet::default());
        store
    };
    let rules = ssr_style_overrides(&build("a"), &build("</style"), &WebTableRegistry::new());
    let mut css = String::new();
    write_scoped_overrides(&rules.expect("the same tree"), "", &mut css);
    assert!(css.contains("<\\/style") && !css.contains("</style"), "{css}");
}
