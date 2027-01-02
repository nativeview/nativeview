//! A rule (`@media`, `@container`, a state) writes every field that the node itself writes.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_backend_web::{StyleSheetCache, WebTableRegistry};
use nativeview_abi::ColorRgba;
use nativeview_store::{
    ChangeSet, GridLine, Length, NodeId, NodeStore, ResourceId, Rgba, RowPatch, RowPatchView, Transaction,
};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BorderStyle, BoxBorders, CornerRadiusMode, CornerShapeKind, Display, GridItem, Layout, Overflow,
    Responsive, Scroll, ScrollSnapAxis, ScrollSnapStrictness, Scrollbars, TextContent, TextOverflow,
    Transform, Typography, Visual, WhiteSpace,
};
use nativeview_tables::StylePatchExt;

#[path = "../../../patch_fields/mod.rs"]
mod fields;
use fields::{body, changed, declarations, same_property, Around, Way, AROUND};

/// The declarations of a node and its rules.
fn css_of(store: &NodeStore, id: NodeId) -> (String, Vec<String>) {
    let (own, rules) = fields::css_of(store, id);
    (own, rules.into_iter().map(|rule| rule.css_rule).collect())
}

/// What each property comes to while all rules apply.
fn cascade(store: &NodeStore, id: NodeId) -> BTreeMap<String, String> {
    cascade_without("nothing", store, id)
}

/// What each property comes to while all rules apply but those with `condition`.
fn cascade_without(condition: &str, store: &NodeStore, id: NodeId) -> BTreeMap<String, String> {
    let (own, mut rules) = fields::css_of(store, id);
    rules.retain(|rule| !rule.css_rule.contains(condition));
    rules.sort_by_key(|rule| (rule.layer_rank, rule.css_rule.matches(&rule.class_name).count()));
    let all = [own.as_str()].into_iter().chain(rules.iter().map(|rule| body(&rule.css_rule)));
    let mut out = BTreeMap::new();
    for (name, value) in all.flat_map(declarations) {
        let names = if name == "overflow" { vec!["overflow-x", "overflow-y"] } else { vec![name] };
        out.extend(names.into_iter().map(|name| (name.to_owned(), value.to_owned())));
    }
    out
}

fn node_with_rules(rules: Vec<StyleRule>) -> (NodeStore, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let id = tx.create();
    tx.set_children(NodeId::ROOT, &[id]);
    tx.edit::<TextContent>(id).text("text");
    tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(rules)));
    tx.commit_into(&mut ChangeSet::default());
    (store, id)
}

#[test]
fn a_line_height_arrives_in_every_kind_of_rule_together_with_the_font_size() {
    for (line_height, css) in [
        (Length::AUTO, "line-height:normal;"),
        (Length::points(0.0), "line-height:0;"),
        (Length::points(28.5), "line-height:28.5px;"),
        (Length::percent(150.0), "line-height:1.5;"),
        (Length::percent(0.0), "line-height:0;"),
    ] {
        let patch = || RowPatch::new().font_size(20.0).line_height(line_height);
        for (kind, rule) in [
            ("media", StyleRule::media(MediaQuery::min_width(600), patch())),
            ("container", StyleRule::container(ContainerQuery::min_width(600), patch())),
            ("state", StyleRule::state(InteractionState::HOVER, patch())),
        ] {
            let (store, id) = node_with_rules(vec![rule]);
            let (_, rules) = css_of(&store, id);
            assert_eq!(rules.len(), 1, "{kind}: {rules:?}");
            assert!(rules[0].contains("font-size:20px;"), "{kind}: {}", rules[0]);
            assert!(rules[0].contains(css), "{kind} {line_height:?}, expected {css}: {}", rules[0]);
        }
    }
}

/// Start of a property, another property, and the values of that with which the first one counts.
type Switch = (&'static str, &'static str, fn(&str) -> bool);

const ONLY_WITH: &[Switch] = &[
    ("mask-", "mask-image", |value| value != "none"),
    ("-webkit-mask-", "mask-image", |value| value != "none"),
    ("border-", "border-style", |value| value != "none"),
    ("border-", "border-width", |value| value != "0"),
    ("outline-", "outline-style", |value| value != "none"),
    ("-webkit-box-orient", "display", |value| value == "-webkit-box"),
    ("-webkit-line-clamp", "display", |value| value == "-webkit-box"),
    ("text-overflow", "overflow", |value| value == "hidden"),
    ("text-decoration-", "text-decoration-line", |value| value != "none"),
];

/// `true` if `rule` decides the value of `property` on a node that writes `own` itself.
fn rule_decides(property: &str, rule: &[(&str, &str)], own: &str) -> bool {
    let switched_off = || {
        ONLY_WITH.iter().any(|&(prefix, switch, on)| {
            property.starts_with(prefix) && rule.iter().any(|&(name, value)| name.starts_with(switch) && !on(value))
        })
    };
    let through_variable = || {
        declarations(own).iter().any(|(name, value)| {
            *name == property && rule.iter().any(|(var, _)| value.contains(&format!("var({var},")))
        })
    };
    rule.iter().any(|(name, _)| same_property(name, property)) || switched_off() || through_variable()
}

#[test]
fn every_field_a_node_writes_is_also_set_and_cleared_by_a_rule() {
    register_core_tables();
    fields::mark_all_used();
    let (mut gaps, mut checked, mut used) = (BTreeMap::new(), 0, BTreeSet::new());
    for (around, table) in AROUND.into_iter().flat_map(|around| fields::tables().into_iter().map(move |table| (around, table))) {
        for field in table.fields {
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let mut cases = Vec::new();
            tx.with_temp_resources(|res| {
                for sample in fields::samples(table, field, res) {
                    let ids = Way::ALL.map(|way| {
                        let id = res.tx().create();
                        fields::style(way, around, &sample, id, res);
                        id
                    });
                    cases.push((sample.name, ids));
                }
            });
            let ids: Vec<NodeId> = cases.iter().flat_map(|(_, ids)| *ids).collect();
            tx.set_children(NodeId::ROOT, &ids);
            tx.commit_into(&mut ChangeSet::default());
            for (name, [own, set, unset, cleared, default]) in cases {
                for (what, id, from, to) in [("set", set, unset, own), ("cleared", cleared, own, default)] {
                    if around == Around::NoRow && what == "cleared" {
                        continue;
                    }
                    let (from, to) = (css_of(&store, from).0, css_of(&store, to).0);
                    let mut properties = changed(&to, &from);
                    properties.extend(changed(&from, &to));
                    let (node, rules) = css_of(&store, id);
                    let rule = rules.first().map_or("", |rule| body(rule));
                    checked += properties.len();
                    for (property, _) in &properties {
                        if rule_decides(property, &declarations(rule), &node)
                            || fields::not_on_this_node(around, table, field, property)
                        {
                            continue;
                        }
                        if let Some(exempt) = fields::not_in_rules(table, field, property) {
                            used.insert(exempt);
                        } else {
                            gaps.entry((table.name, field.name, what, (*property).to_owned()))
                                .or_insert_with(|| format!("{name} beside {around:?}: `{rule}`"));
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 1000, "the fields must write something: {checked}");
    let list: Vec<String> = gaps
        .iter()
        .map(|((table, field, what, property), at)| format!("{table}.{field} {what}: no `{property}` ({at})"))
        .collect();
    assert!(list.is_empty(), "{} gaps\n{}", list.len(), list.join("\n"));
    for (table, field, why) in fields::NO_SAMPLE {
        let known = fields::tables().iter().any(|t| t.name == *table && t.fields.iter().any(|f| f.name == *field));
        assert!(known, "{table}.{field} is gone, take it off the list: {why}");
    }
    for (index, exempt) in fields::NOT_IN_RULES.iter().enumerate() {
        assert!(used.contains(&index), "works in a rule now, take it off the list: {exempt:?}");
    }
}

#[test]
fn an_impossible_line_height_leaves_the_one_of_the_node() {
    for height in [Length::points(-4.0), Length::percent(-1.0)] {
        let rule = StyleRule::media(MediaQuery::min_width(600), RowPatch::new().font_size(20.0).line_height(height));
        let (store, id) = node_with_rules(vec![rule]);
        let (_, rules) = css_of(&store, id);
        assert!(rules[0].contains("{font-size:20px;}"), "{height:?}: {}", rules[0]);
    }
}

#[test]
fn a_clamp_in_a_rule_reads_the_mark_of_the_parent_and_text_is_no_box_without_it() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = |tx: &mut Transaction<'_>, mark: TextOverflow, lines: u16, text: bool| {
        let (parent, id) = (tx.create(), tx.create());
        tx.edit::<Typography>(parent).text_overflow(mark);
        if text {
            tx.edit::<TextContent>(id).text("text");
        }
        let rule = StyleRule::media(MediaQuery::min_width(600), RowPatch::new().max_lines(lines));
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![rule])));
        tx.set_children(parent, &[id]);
        (parent, id)
    };
    let nodes = [
        node(&mut tx, TextOverflow::Clip, 2, true),
        node(&mut tx, TextOverflow::Ellipsis, 2, true),
        node(&mut tx, TextOverflow::Ellipsis, 0, true),
        node(&mut tx, TextOverflow::Ellipsis, 0, false),
    ];
    tx.set_children(NodeId::ROOT, &nodes.map(|(parent, _)| parent));
    // All four have the same row words but for the rule: no shared class may mix them up.
    tx.commit_into(&mut ChangeSet::default());
    let mut sheet = StyleSheetCache::new();
    let systems = WebTableRegistry::default();
    let classes = nodes.map(|(_, id)| sheet.resolve_node(&store, id, &systems).classes.clone());
    let css = sheet.serialize_css().0;
    for (class, decls) in classes.iter().zip([
        "{display:block;overflow:hidden;max-height:2lh;}",
        "{display:-webkit-box;overflow:hidden;-webkit-box-orient:vertical;-webkit-line-clamp:2;}",
        "{-webkit-line-clamp:none;display:block;overflow-x:visible;overflow-y:visible;max-height:none;}",
        "{-webkit-line-clamp:none;display:flex;overflow-x:visible;overflow-y:visible;max-height:none;}",
    ]) {
        let rule = class.split(' ').next_back().expect("the class of the rule");
        assert!(css.contains(&format!(".{rule}{decls}")), "{rule} {decls}:\n{css}");
    }
}

#[test]
fn a_clamp_does_not_show_a_hidden_node_and_survives_another_display() {
    let rule = |patch| StyleRule::media(MediaQuery::min_width(600), patch);
    let css = |display: Display, patch: RowPatch| {
        let (mut store, id) = node_with_rules(vec![rule(patch)]);
        let mut tx = store.tx();
        tx.edit::<Layout>(id).display(display);
        tx.edit::<Typography>(id).max_lines(core::num::NonZeroU16::new(2));
        tx.commit_into(&mut ChangeSet::default());
        let (own, rules) = css_of(&store, id);
        (own, rules.concat())
    };
    let (own, shown) = css(Display::None, RowPatch::new().display(Display::Flex));
    assert!(own.contains("display:none;") && !own.contains("-webkit-box;"), "{own}");
    assert!(shown.contains("display:flex;display:-webkit-box;"), "{shown}");
    let (_, clamped) = css(Display::None, RowPatch::new().max_lines(3));
    assert!(clamped.contains("-webkit-line-clamp:3;") && !clamped.contains("display:"), "{clamped}");
    let (own, hidden) = css(Display::Flex, RowPatch::new().display(Display::None));
    assert!(own.contains("display:-webkit-box;"), "{own}");
    assert!(hidden.contains("{display:none;") && !hidden.contains("-webkit-box;"), "{hidden}");
}

#[test]
fn a_rule_keeps_what_the_node_says_about_the_same_declaration() {
    let mut patch = RowPatch::new();
    patch.set(GridItem::COLUMN_START, GridLine::Line(2));
    patch.set(Scroll::SCROLL_SNAP_STRICTNESS, ScrollSnapStrictness::Mandatory);
    patch.set(Transform::SKEW_X, 0.0);
    let (mut store, id) = node_with_rules(vec![StyleRule::media(MediaQuery::min_width(600), patch)]);
    let mut tx = store.tx();
    tx.edit::<GridItem>(id).column_end(GridLine::Span(3));
    tx.edit::<Scroll>(id).scroll_snap_axis(ScrollSnapAxis::X);
    tx.edit::<Transform>(id).skew_x(10.0);
    tx.commit_into(&mut ChangeSet::default());
    let (own, rules) = css_of(&store, id);
    let rules = rules.concat();
    assert!(rules.contains("grid-column-start:2;") && !rules.contains("grid-column-end"), "{rules}");
    assert!(rules.contains("scroll-snap-type:x mandatory;"), "{rules}");
    // Inline, the transform of the node would win over every rule.
    assert!(own.contains("transform:skewX(10deg);") && rules.contains("transform:none;"), "{own} {rules}");
}

fn always(patch: RowPatch) -> StyleRule {
    StyleRule::media(MediaQuery::min_width(1), patch)
}

fn then(patch: RowPatch) -> StyleRule {
    StyleRule::media(MediaQuery::min_width(2), patch)
}

#[test]
fn no_rule_shows_a_clamped_text_that_another_rule_hides() {
    let hide = || RowPatch::new().display(Display::None);
    let others = || {
        [
            RowPatch::new().with(Layout::MAX_HEIGHT, Length::points(60.0)),
            RowPatch::new().with(Typography::WHITE_SPACE, WhiteSpace::NoWrap),
            RowPatch::new().with(Visual::OVERFLOW_X, Overflow::Visible),
            RowPatch::new().with(Visual::OVERFLOW_Y, Overflow::Auto),
            RowPatch::new().with(Scroll::SCROLLBARS, Scrollbars::Always),
            RowPatch::new().with(Typography::TEXT_OVERFLOW, TextOverflow::Clip),
            RowPatch::new().max_lines(0),
            RowPatch::new().max_lines(1),
            RowPatch::new().max_lines(5),
        ]
    };
    for lines in [0, 1, 2] {
        for (index, patch) in others().into_iter().enumerate() {
            let state = StyleRule::state(InteractionState::SELECTED, others()[index].clone());
            for rules in [
                vec![always(hide()), then(patch.clone())],
                vec![always(patch), then(hide())],
                vec![always(hide()), state],
            ] {
                let (mut store, id) = node_with_rules(rules);
                let mut tx = store.tx();
                tx.edit::<Typography>(id).max_lines(core::num::NonZeroU16::new(lines));
                tx.commit_into(&mut ChangeSet::default());
                let (own, rules) = css_of(&store, id);
                assert_eq!(cascade(&store, id)["display"], "none", "{lines} lines, {index}: {own} {rules:?}");
            }
        }
    }
}

#[test]
fn a_rule_that_sizes_a_clamped_node_leaves_the_clamp_of_another_rule() {
    let (mut store, id) = node_with_rules(vec![
        always(RowPatch::new().max_lines(5)),
        then(RowPatch::new().with(Layout::MAX_HEIGHT, Length::points(60.0))),
    ]);
    let mut tx = store.tx();
    tx.edit::<Typography>(id).max_lines(core::num::NonZeroU16::new(2));
    tx.commit_into(&mut ChangeSet::default());
    let css = cascade(&store, id);
    assert_eq!((&*css["-webkit-line-clamp"], &*css["max-height"]), ("5", "60px"), "{css:?}");
}

#[test]
fn ending_a_clamp_keeps_what_other_rules_say() {
    for swap in [false, true] {
        let end = RowPatch::new().max_lines(0);
        let say = RowPatch::new()
            .display(Display::Grid)
            .with(Layout::MAX_HEIGHT, Length::points(60.0))
            .with(Visual::OVERFLOW_X, Overflow::Auto)
            .with(Visual::OVERFLOW_Y, Overflow::Auto);
        let rules = if swap { vec![always(say), then(end)] } else { vec![always(end), then(say)] };
        let (store, id) = node_with_rules(rules);
        let css = cascade(&store, id);
        assert_eq!(css["display"], "grid", "{css:?}");
        assert_eq!((&*css["max-height"], &*css["overflow-x"]), ("60px", "auto"), "{css:?}");
    }
}

#[test]
fn a_border_rule_says_nothing_that_it_was_not_told() {
    let line = |style| RowPatch::new().border_width(1.0).border_style(style);
    for (first, second, style) in [
        (line(BorderStyle::Dashed), RowPatch::new().border_width(3.0), "dashed"),
        (line(BorderStyle::None), RowPatch::new().border_width(3.0), "none"),
        (line(BorderStyle::Dashed), RowPatch::new().border_width(3.0).border_color(Rgba::BLACK.into()), "dashed"),
    ] {
        for row in [false, true] {
            let (mut store, id) = node_with_rules(vec![always(first.clone()), then(second.clone())]);
            if row {
                let mut tx = store.tx();
                tx.edit::<Visual>(id).background(Rgba::rgb(9, 9, 9));
                tx.commit_into(&mut ChangeSet::default());
            }
            let css = cascade(&store, id);
            assert_eq!((&*css["border-width"], &*css["border-style"]), ("3px", style), "{css:?}");
        }
    }
}

#[test]
fn clearing_a_fill_leaves_the_color_of_another_rule() {
    let fill = |tx: &mut Transaction<'_>, id| {
        tx.with_temp_resources(|res| {
            let fill = BackgroundFillRes(BackgroundFill::linear(
                45.0,
                vec![GradientStop::new(0.0, ColorRgba::rgb(1, 2, 3)), GradientStop::new(1.0, ColorRgba::rgb(4, 5, 6))],
            ));
            let fill = res.intern(&fill);
            let patch = RowPatch::new().with_res_id(Visual::BACKGROUND_FILL, fill);
            res.tx().apply_row_patch(id, RowPatchView::from_words(&fields::patch_words(&patch)).expect("a patch"));
        });
    };
    fields::mark_all_used();
    let clear = || RowPatch::new().with_res_id(Visual::BACKGROUND_FILL, ResourceId::NONE);
    let color = || RowPatch::new().with(Visual::BACKGROUND, Rgba::rgb(0, 0, 255));
    for filled in [false, true] {
        for (rules, expected) in [
            (vec![always(color()), then(clear())], "#0000ff"),
            (vec![always(clear()), then(color())], "#0000ff"),
            (vec![always(clear())], "#ff0000"),
        ] {
            let (mut store, id) = node_with_rules(rules);
            let mut tx = store.tx();
            tx.edit::<Visual>(id).background(Rgba::rgb(255, 0, 0));
            if filled {
                fill(&mut tx, id);
            }
            tx.commit_into(&mut ChangeSet::default());
            let (own, rules) = css_of(&store, id);
            let css = cascade(&store, id);
            let color = css.get("background-color").or(css.get("background").filter(|_| !filled));
            assert_eq!(color.map(String::as_str), Some(expected), "filled {filled}: {own} {rules:?}");
            assert!(filled || !rules.concat().contains("background-color:#ff0000"), "{rules:?}");
        }
    }
}

#[test]
fn a_clamp_ends_with_the_rule_that_ends_it_whatever_a_third_rule_says() {
    let thirds = || {
        [
            RowPatch::new().with(Layout::ORDER, 3),
            RowPatch::new().display(Display::Grid),
            RowPatch::new().display(Display::None),
            RowPatch::new().with(Layout::MAX_HEIGHT, Length::points(60.0)),
            RowPatch::new().with(Visual::OVERFLOW_X, Overflow::Auto).with(Visual::OVERFLOW_Y, Overflow::Auto),
            RowPatch::new().with(Scroll::SCROLLBARS, Scrollbars::Always),
        ]
    };
    for mark in [TextOverflow::Ellipsis, TextOverflow::Clip] {
        for own_lines in [0, 2] {
            for (index, third) in thirds().into_iter().enumerate() {
                let at = |width, patch: &RowPatch| StyleRule::media(MediaQuery::min_width(width), patch.clone());
                let node = |rules| {
                    let (mut store, id) = node_with_rules(rules);
                    let mut tx = store.tx();
                    tx.edit::<Typography>(id).max_lines(core::num::NonZeroU16::new(own_lines)).text_overflow(mark);
                    tx.commit_into(&mut ChangeSet::default());
                    (store, id)
                };
                let what = format!("{mark:?}, {own_lines} lines, {index}");
                let clamp = RowPatch::new().max_lines(3);
                // The third rule stands below, between or above the two others and does not apply.
                for far in [1, 3, 5] {
                    let condition = format!("({far}px <= width)");
                    let end = at(4, &RowPatch::new().max_lines(0));
                    let (store, id) = node(vec![at(far, &third), at(2, &clamp), end]);
                    let css = cascade_without(&condition, &store, id);
                    let got = ["display", "-webkit-line-clamp", "max-height", "overflow-x", "overflow-y"].map(|name| &*css[name]);
                    assert_eq!(got, ["block", "none", "none", "visible", "visible"], "{what}, at {far}: {css:?}");

                    let begin = at(4, &clamp);
                    let (store, id) = node(vec![at(far, &third), at(2, &RowPatch::new().max_lines(0)), begin]);
                    let css = cascade_without(&condition, &store, id);
                    let (display, height) = match mark {
                        TextOverflow::Clip => ("block", "3lh"),
                        _ => ("-webkit-box", "none"),
                    };
                    let got = ["display", "max-height", "overflow-x", "overflow-y"].map(|name| &*css[name]);
                    assert_eq!(got, [display, height, "hidden", "hidden"], "{what}, at {far}: {css:?}");
                }
                // And while it applies, it says what it says. (Beside a clamp of the node, a rule
                // writes that clamp again, which does not know the rule that ends it.)
                if own_lines != 0 {
                    continue;
                }
                let (store, id) = node(vec![at(1, &third), at(2, &clamp), at(4, &RowPatch::new().max_lines(0))]);
                let css = cascade(&store, id);
                let expected = [
                    ("display", "block"),
                    ("display", "grid"),
                    ("display", "none"),
                    ("max-height", "60px"),
                    ("overflow-x", "auto"),
                    ("display", "block"),
                ][index];
                assert_eq!(css[expected.0], expected.1, "{what}: {css:?}");
            }
        }
    }
}

#[test]
fn what_a_rule_gives_back_leaves_the_radius_and_the_border_of_another_rule() {
    let red = || Rgba::rgb(255, 0, 0);
    let radius = || RowPatch::new().with(Visual::BORDER_RADIUS, 9.0);
    let line = || RowPatch::new().with(Visual::BORDER_WIDTH, 1.0).with(Visual::BORDER_COLOR, red());
    let explicit = || RowPatch::new().with(Visual::CORNER_RADIUS_MODE, CornerRadiusMode::Explicit);
    let shape = |shape| RowPatch::new().with(Visual::CORNER_SHAPE, shape);
    fields::mark_all_used();
    type Node = fn(&mut Transaction<'_>, NodeId);
    let concentric: Node = |tx, id| {
        tx.edit::<Visual>(id).border_radius(12.0).corner_radius_mode(CornerRadiusMode::Concentric);
    };
    let square: Node = |tx, id| {
        tx.edit::<Visual>(id).border_radius(12.0).corner_shape(CornerShapeKind::Square);
    };
    let side: Node = |tx, id| {
        let mut sides = BoxBorders::EMPTY;
        sides.set_side_width(2, 3.0);
        tx.edit::<Visual>(id).box_borders(Some(&sides));
    };
    let no_sides = || RowPatch::new().with_res_id(Visual::BOX_BORDERS, ResourceId::NONE);
    for (node, pair, expected) in [
        (concentric, [radius(), explicit()], vec![("border-radius", "9px")]),
        (concentric, [shape(CornerShapeKind::Square), explicit()], vec![("border-radius", "0px")]),
        (square, [radius(), shape(CornerShapeKind::Round)], vec![("border-radius", "9px")]),
        (side, [line(), no_sides()], vec![("border-width", "1px"), ("border-style", "solid"), ("border-color", "#ff0000")]),
    ] {
        for swap in [false, true] {
            let [first, second] = pair.clone();
            let rules = if swap { [second, first] } else { [first, second] };
            let [first, second] = rules;
            let (mut store, id) = node_with_rules(vec![always(first), then(second)]);
            let mut tx = store.tx();
            node(&mut tx, id);
            tx.commit_into(&mut ChangeSet::default());
            let css = cascade(&store, id);
            for (name, value) in &expected {
                let got = css[*name].strip_prefix("max(").map_or(&*css[*name], |rest| &rest[..rest.find(',').unwrap()]);
                let got = if got.starts_with("var(--nv-cr-min,") { &*css["--nv-cr-min"] } else { got };
                assert_eq!(got, *value, "{pair:?}, swapped {swap}: {css:?}");
            }
        }
    }
}
