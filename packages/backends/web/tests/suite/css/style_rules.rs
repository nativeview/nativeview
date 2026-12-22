//! Comprehensive Web CSS Option-5 40-layer `@layer` ladder & unified `StyleRules` /
//! `NodeSelectors` emission tests (Style IR v2 Slice S1).

use nativeview_backend_web::css::state::{named_group_class_with, named_peer_class_with};
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{NV_BASE_RESET_CSS, WebBackend};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::{MediaContrast, MediaOrientation, MediaQuery};
use nativeview_tables::rules::{
    AttrMatch, ContainerAtom, HasChildPredicate, NodeSelectors, RulePredicate, StructuralFlags,
    StyleRule, StyleRules, TargetStateMatch, LAYER_COUNT, LAYER_NAMES,
};
use nativeview_tables::tables::{ContainerType, Interaction, Layout, Responsive, Visual};

#[test]
fn base_reset_declares_exact_40_layer_option5_ladder_in_canonical_order() {
    assert_eq!(LAYER_COUNT, 40);
    let expected = format!("@layer nv-base,{};", LAYER_NAMES.join(","));
    assert!(
        NV_BASE_RESET_CSS.starts_with(&expected),
        "NV_BASE_RESET_CSS must declare the exact 40-layer ladder:\nexpected prefix: {expected}\ngot: {}",
        &NV_BASE_RESET_CSS[..NV_BASE_RESET_CSS.find(';').unwrap_or(100) + 1]
    );
}

#[test]
fn compound_media_multi_container_hover_print_named_group_peer_data_has_and_not_first_emit_exact_css() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (card, peer, target, print_node, nfc_node) = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card).container_type(ContainerType::InlineSize);
        tx.edit::<Responsive>(card)
            .container_name("outer")
            .selector_meta(Some(&NodeSelectors::new().with_group_name("card")));

        let inner = tx.create();
        tx.edit::<Layout>(inner).container_type(ContainerType::InlineSize);
        tx.edit::<Responsive>(inner).container_name("inner");

        let peer = tx.create();
        tx.edit::<Interaction>(peer).is_peer(true);
        tx.edit::<Responsive>(peer).selector_meta(Some(
            &NodeSelectors::new()
                .with_peer_name("chk")
                .with_data_flag("ready")
                .with_data_attr("state", "open"),
        ));

        // 1. Compound `md:@sm/outer:@md/inner:group-hover/card:peer-checked/chk:data-[state=open]:has(>:checked):hover`
        let target = tx.create();
        let mut p_compound = RowPatch::new();
        p_compound.set(Visual::BACKGROUND, Rgba::rgb(37, 99, 235));
        let mut p_disabled = RowPatch::new();
        p_disabled.set(Visual::OPACITY, 0.4);
        tx.edit::<Responsive>(target).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(768))
                    .with_container(ContainerAtom::named("outer", ContainerQuery::min_width(400)))
                    .with_container(ContainerAtom::named("inner", ContainerQuery::min_width(240)))
                    .with_self_state(InteractionState::HOVER)
                    .with_group(TargetStateMatch::named("card", InteractionState::HOVER))
                    .with_peer(TargetStateMatch::named("chk", InteractionState::CHECKED))
                    .with_attr(AttrMatch::equals("state", "open"))
                    .with_has_child(HasChildPredicate::state(InteractionState::CHECKED, true)),
                p_compound,
            ),
            StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(768))
                    .with_container(ContainerAtom::named("inner", ContainerQuery::min_width(240)))
                    .with_self_state(InteractionState::DISABLED),
                p_disabled,
            ),
        ])));

        // 2. `@media print`, `@media not print`, orientation, prefers-contrast, forced-colors.
        let print_node = tx.create();
        let mut p_print = RowPatch::new();
        p_print.set(Visual::OPACITY, 0.9);
        let mut p_not_print = RowPatch::new();
        p_not_print.set(Visual::OPACITY, 0.8);
        tx.edit::<Responsive>(print_node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(
                MediaQuery::print()
                    .and_contrast(MediaContrast::More)
                    .and_forced_colors(true),
                p_print,
            ),
            StyleRule::media(
                MediaQuery::not_print()
                    .and_min_width(640)
                    .and_orientation(MediaOrientation::Landscape),
                p_not_print,
            ),
        ])));

        // 3. `NOT_FIRST_CHILD` (`divide-*` selector).
        let nfc_node = tx.create();
        let mut p_nfc = RowPatch::new();
        p_nfc.set(Visual::BORDER_WIDTH, 1.0);
        tx.edit::<Responsive>(nfc_node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_structural(StructuralFlags::NOT_FIRST_CHILD),
                p_nfc,
            ),
        ])));

        tx.set_children(inner, &[peer, target]);
        tx.set_children(card, &[inner, print_node, nfc_node]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, peer, target, print_node, nfc_node)
    };
    let _ = (card, peer, target, print_node, nfc_node);

    let mut web = WebBackend::new();
    web.set_css_class_naming(CssClassNaming::Readable);
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;
    let html = &ssr.html;

    let grp_card = named_group_class_with(CssClassNaming::Readable, "card");
    let peer_chk = named_peer_class_with(CssClassNaming::Readable, "chk");

    // SSR HTML carries named group/peer marker classes, anonymous `.nv-peer`, and `data-*` attrs!
    assert!(html.contains(&grp_card), "missing named group class {grp_card} in HTML:\n{html}");
    assert!(html.contains("nv-peer"), "missing anonymous .nv-peer class in HTML:\n{html}");
    assert!(html.contains(&peer_chk), "missing named peer class {peer_chk} in HTML:\n{html}");
    assert!(html.contains("data-ready=\"\""), "missing data-ready in HTML:\n{html}");
    assert!(html.contains("data-state=\"open\""), "missing data-state=\"open\" in HTML:\n{html}");

    // Compound rule emits inside `@layer nv-st3-mcq`, conjoining `(hover:hover)` with `(768px <= width)`
    // and nesting both `@container outer` and `@container inner`, plus named group/peer/data/:has!
    let expected_media = "@layer nv-st3-mcq{@media (768px <= width) and (hover:hover){@container outer (400px <= width){@container inner (240px <= width){";
    assert!(
        css.contains(expected_media),
        "expected compound nested media+multi-container+hover-guard in nv-st3-mcq:\n{css}"
    );
    assert!(
        css.contains(&format!(".{grp_card}:hover .{peer_chk}:is(:checked,[aria-checked=\"true\"]) ~ .nv-r-")),
        "expected named group + named peer combinator:\n{css}"
    );
    assert!(
        css.contains(":hover[data-state=\"open\"]:has(> :is(:checked,[aria-checked=\"true\"])){background-color:#2563eb;}"),
        "expected self :hover + [data-state=\"open\"] + :has(> :checked):\n{css}"
    );

    // Disabled compound rule lands in `@layer nv-st8-mcq` (strictly after `nv-st3-mcq`)!
    let idx_hover = css.find("@layer nv-st3-mcq{").expect("nv-st3-mcq");
    let idx_disabled = css.find("@layer nv-st8-mcq{").expect("nv-st8-mcq");
    assert!(idx_hover < idx_disabled, "nv-st3-mcq must precede nv-st8-mcq:\n{css}");

    // `@media print`, `@media not print`, contrast, forced-colors, orientation (batched in `@layer nv-m`)!
    assert!(
        css.contains("@layer nv-m{@media print and (prefers-contrast:more) and (forced-colors:active){"),
        "expected @media print + prefers-contrast + forced-colors:\n{css}"
    );
    assert!(
        css.contains("@media not print{@media (640px <= width) and (orientation:landscape){"),
        "expected nested @media not print + width + orientation:\n{css}"
    );

    // `NOT_FIRST_CHILD` emits `:where(.cls > :not([hidden]) ~ :not([hidden]))`!
    assert!(
        css.contains(":where(.nv-s-") && css.contains(" > :not([hidden]) ~ :not([hidden])){border-width:1px;}"),
        "expected :where(.cls > :not([hidden]) ~ :not([hidden])) for NOT_FIRST_CHILD:\n{css}"
    );
}
