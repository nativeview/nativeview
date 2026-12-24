//! Comprehensive Web CSS Option-5 40-layer `@layer` ladder & unified `StyleRules` /
//! `NodeSelectors` emission tests (Style IR v2 Slice S1 + adversarial review regressions).

use nativeview_backend_web::css::state::{named_group_class_with, named_peer_class_with};
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::media_css::write_media_css_condition;
use nativeview_backend_web::{NV_BASE_RESET_CSS, WebBackend};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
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
    {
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

        // Finding #1: `NOT_FIRST_CHILD` targets `nfc_node` ITSELF (preceding visible sibling `~ .cls`),
        // NOT `nfc_node`'s children!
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
    }

    let mut web = WebBackend::new();
    web.set_css_class_naming(CssClassNaming::Readable);
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;
    let html = &ssr.html;

    let grp_card = named_group_class_with(CssClassNaming::Readable, "card");
    let peer_chk = named_peer_class_with(CssClassNaming::Readable, "chk");

    assert!(html.contains(&grp_card), "missing named group class {grp_card}:\n{html}");
    assert!(html.contains("nv-peer"), "missing anonymous .nv-peer class:\n{html}");
    assert!(html.contains(&peer_chk), "missing named peer class {peer_chk}:\n{html}");
    assert!(html.contains("data-ready=\"\""), "missing data-ready:\n{html}");
    assert!(html.contains("data-state=\"open\""), "missing data-state=\"open\":\n{html}");

    let expected_media = "@layer nv-st3-mcq{@media (768px <= width) and (hover:hover){@container outer (400px <= width){@container inner (240px <= width){";
    assert!(css.contains(expected_media), "missing compound media+container:\n{css}");
    assert!(
        css.contains(&format!(
            ":where(.{grp_card}:hover) :where(.{peer_chk}:is(:checked,[aria-checked=\"true\"])) ~ .nv-r-"
        )),
        "expected :where()-wrapped zero-specificity group+peer prefix:\n{css}"
    );
    assert!(
        css.contains(":where(:hover[data-state=\"open\"]:has(> :is(:checked,[aria-checked=\"true\"]))){background-color:#2563eb;}"),
        "expected :where()-wrapped self modifiers:\n{css}"
    );

    let idx_hover = css.find("@layer nv-st3-mcq{").expect("nv-st3-mcq");
    let idx_disabled = css.find("@layer nv-st8-mcq{").expect("nv-st8-mcq");
    assert!(idx_hover < idx_disabled, "nv-st3-mcq must precede nv-st8-mcq:\n{css}");

    assert!(
        css.contains("@layer nv-m{@media print and (prefers-contrast:more) and (forced-colors:active){"),
        "expected @media print + contrast + forced-colors:\n{css}"
    );
    assert!(
        css.contains("@media not print{@media (640px <= width) and (orientation:landscape){"),
        "expected nested @media not print:\n{css}"
    );

    // Finding #1: NOT_FIRST_CHILD targets `.nv-s-*` itself (`:where(:not([hidden]):not([style*="display:none"],[style*="display: none"])) ~ .nv-s-`)!
    assert!(
        css.contains(":where(:not([hidden]):not([style*=\"display:none\"],[style*=\"display: none\"])) ~ .nv-s-"),
        "NOT_FIRST_CHILD must target the node itself, not its children:\n{css}"
    );
    assert!(
        !css.contains(" > :not([hidden]) ~ :not([hidden])"),
        "must not emit child-targeting NOT_FIRST_CHILD selector:\n{css}"
    );
}

/// Findings #3, #7, #8, #9, #10 regressions:
/// - `@scope` anchored-fallback with `:disabled`, `group-hover`, and `peer-checked`,
/// - combined `pred.group` + `self_mask` `GROUP_*` emitting BOTH ancestor selectors,
/// - uniform `:where(...)` specificity and deterministic intra-layer ordering,
/// - `<` escaped as `\3c ` in `data-*` string values (no `</style>` breakout),
/// - unified `not print` conjunction handling in `write_media_css_condition`.
#[test]
fn anchored_scope_disabled_group_peer_dual_group_escape_and_not_print_regressions() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let node = tx.create();
        let mut p1 = RowPatch::new();
        p1.set(Visual::OPACITY, 0.5);
        let mut p2 = RowPatch::new();
        p2.set(Visual::OPACITY, 0.6);
        let mut p3 = RowPatch::new();
        p3.set(Visual::OPACITY, 0.7);
        let mut p4 = RowPatch::new();
        p4.set(Visual::OPACITY, 0.8);
        let mut p5 = RowPatch::new();
        p5.set(Visual::OPACITY, 0.9);
        tx.edit::<Responsive>(node).style_rules(Some(&StyleRules::new(vec![
            // 1. `@container anchored(fallback: flip-block)` + `:disabled`
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(
                    AnchoredFallbackQuery::FlipBlock,
                ))
                .with_self_state(InteractionState::DISABLED),
                p1,
            ),
            // 2. `@container anchored(fallback: flip-block)` + `group-hover`
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(
                    AnchoredFallbackQuery::FlipBlock,
                ))
                .with_group(TargetStateMatch::unnamed(InteractionState::HOVER)),
                p2,
            ),
            // 3. `@container anchored(fallback: flip-block)` + `peer-checked`
            StyleRule::new(
                RulePredicate::container(ContainerQuery::anchored_fallback(
                    AnchoredFallbackQuery::FlipBlock,
                ))
                .with_peer(TargetStateMatch::unnamed(InteractionState::CHECKED)),
                p3,
            ),
            // 4. BOTH named `pred.group` AND `self_mask = GROUP_OPEN` -> both ancestors emitted!
            StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_OPEN)
                    .with_group(TargetStateMatch::named("outer", InteractionState::HOVER)),
                p4,
            ),
            // 5. `</style>` inside `data-*` attribute value must escape `<` as `\3c `!
            StyleRule::new(
                RulePredicate::default().with_attr(AttrMatch::equals("x", "</style><script>")),
                p5,
            ),
        ])));
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.set_css_class_naming(CssClassNaming::Readable);
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    // 1. `@scope` + `:disabled` emits single `:scope .cls:where(:disabled,[aria-disabled="true"])` (no un-scoped comma branch!).
    assert!(
        css.contains(":scope .nv-r-") && css.contains(":where(:disabled,[aria-disabled=\"true\"]){opacity:0.5;}"),
        "expected single scoped :where(:disabled,[aria-disabled=\"true\"]) selector:\n{css}"
    );
    assert!(
        !css.contains(",.nv-r-") && !css.contains(",.nv-s-"),
        "anchored @scope must never emit an un-scoped comma branch:\n{css}"
    );

    // 2 & 3. `@scope` + `group-hover` / `peer-checked` matches both outside and inside `@scope` root.
    assert!(
        css.contains(":is(:where(.nv-grp:hover) :scope .nv-r-")
            && css.contains(",:scope :where(.nv-grp:hover) .nv-r-"),
        "expected dual outside/inside @scope group-hover selector:\n{css}"
    );
    assert!(
        css.contains(":is(:where(.nv-peer:is(:checked,[aria-checked=\"true\"])) ~ :scope .nv-r-")
            && css.contains(",:scope :where(.nv-peer:is(:checked,[aria-checked=\"true\"])) ~ .nv-r-"),
        "expected dual outside/inside @scope peer-checked selector:\n{css}"
    );

    // 4. Both `pred.group` (`group/outer:hover`) and `self_mask` (`GROUP_OPEN`) emitted together!
    let grp_outer = named_group_class_with(CssClassNaming::Readable, "outer");
    assert!(
        css.contains(&format!(
            ":where(.{grp_outer}:hover) :where(.nv-grp[aria-expanded=\"true\"]) .nv-s-"
        )),
        "both named pred.group and self_mask GROUP_OPEN must be emitted:\n{css}"
    );

    // 5. `<` escaped as `\3c ` so `</style>` can never appear raw inside `<style>`!
    assert!(
        !css.contains("</style>"),
        "raw `</style>` must never appear in emitted CSS:\n{css}"
    );
    assert!(
        css.contains("[data-x=\"\\3c /style>\\3c script>\"]"),
        "expected \\3c  escaped `<` in CSS attribute string:\n{css}"
    );

    // 6. Nit #10: `write_media_css_condition` emits `not print` standalone and rejects mixed `not print + width`
    //    (forcing callers onto unified `write_with_media_wrappers` nested `@media not print{@media ...}`).
    let mut s = String::new();
    assert!(write_media_css_condition(&MediaQuery::not_print(), &mut s));
    assert_eq!(s, "not print");
    s.clear();
    assert!(
        !write_media_css_condition(&MediaQuery::not_print().and_min_width(640), &mut s),
        "mixed not print + width must not silently downgrade to `screen`"
    );
}
