use nativeview_abi::{ColorRgba, Key64};
use nativeview_store::{FlatResource, ResourceId, RowPatch, SemanticColorSlot};

use crate::container::ContainerQuery;
use crate::interaction::InteractionState;
use crate::media::{MediaContrast, MediaContrastPref, MediaEnv, MediaOrientation, MediaQuery};
use crate::style::ext::StylePatchExt;
use crate::tables::{Display, Layout, Visual};

use super::*;

#[test]
fn style_rules_round_trip_compound_predicates_and_summary_mask() {
    let mut patch_layout = RowPatch::new().padding(16.0);
    patch_layout.set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role(0));

    let rule1 = StyleRule::new(
        RulePredicate::media(MediaQuery::min_width(768).and_print())
            .with_container(ContainerAtom::unnamed(ContainerQuery::min_width(400)))
            .with_container(ContainerAtom::named("card", ContainerQuery::max_width(800)))
            .with_self_state(InteractionState::HOVER | InteractionState::PRESSED)
            .with_group(TargetStateMatch::named("sidebar", InteractionState::OPEN))
            .with_peer(TargetStateMatch::unnamed(InteractionState::CHECKED))
            .with_attr(AttrMatch::equals("state", "active"))
            .with_has_child(HasChildPredicate {
                state: InteractionState::INVALID,
                attr: Some(AttrMatch::exists("err")),
                direct_only: true,
            })
            .with_structural(StructuralFlags::NOT_FIRST_CHILD),
        patch_layout,
    );

    let rules = StyleRules::new(vec![rule1]);
    let mut words = Vec::new();
    assert!(rules.write_words(&mut words));
    assert!(StyleRules::validate(&words));

    let view = StyleRulesView::from_slice(&words);
    assert_eq!(view.len(), 1);
    let sm = view.summary_mask();
    assert!(sm.contains(RuleSummaryMask::HAS_MEDIA));
    assert!(sm.contains(RuleSummaryMask::HAS_PRINT));
    assert!(sm.contains(RuleSummaryMask::HAS_CONTAINER));
    assert!(sm.contains(RuleSummaryMask::HAS_SELF_STATE));
    assert!(sm.contains(RuleSummaryMask::HAS_GROUP));
    assert!(sm.contains(RuleSummaryMask::HAS_PEER));
    assert!(sm.contains(RuleSummaryMask::HAS_DATA_ATTR));
    assert!(sm.contains(RuleSummaryMask::HAS_CHILD_HAS));
    assert!(sm.contains(RuleSummaryMask::HAS_NOT_FIRST_CHILD));
    assert!(sm.contains(RuleSummaryMask::HAS_SEMANTIC_COLORS));
    assert!(sm.contains(RuleSummaryMask::AFFECTS_LAYOUT));
    assert!(sm.contains(RuleSummaryMask::AFFECTS_VISUAL));

    let rv = view.iter().next().expect("one rule");
    assert_eq!(rv.predicate.media, Some(MediaQuery::min_width(768).and_print()));
    assert_eq!(rv.predicate.container_count, 2);
    let cs: Vec<_> = rv.predicate.containers_iter().collect();
    assert_eq!(cs[0].name, None);
    assert_eq!(cs[1].name, Some("card"));
    assert_eq!(cs[1].name_key, Key64::of("card"));
    assert_eq!(rv.predicate.self_mask, InteractionState::HOVER | InteractionState::PRESSED);
    assert_eq!(rv.predicate.group.unwrap().name, Some("sidebar"));
    assert_eq!(rv.predicate.peer.unwrap().state, InteractionState::CHECKED);
    let attrs: Vec<_> = rv.predicate.attrs_iter().collect();
    assert_eq!(attrs.len(), 1);
    assert_eq!(attrs[0].key, "state");
    assert_eq!(attrs[0].value.unwrap().1, "active");
    let hc = rv.predicate.has_child.unwrap();
    assert!(hc.direct_only);
    assert_eq!(hc.state, InteractionState::INVALID);
    assert_eq!(hc.attr.unwrap().key, "err");
    assert!(rv.predicate.structural.contains(StructuralFlags::NOT_FIRST_CHILD));
    // Hover (tier 3) + Media+Container (axis 3) => 4 + 3*4 + 3 = 19 (`nv-st3-mcq`).
    assert_eq!(rv.predicate.layer_rank(), 19);
    assert_eq!(layer_name(19), "nv-st3-mcq");

    // Forged summary mask must be rejected on ingress validation.
    let mut forged = words.clone();
    forged[1] ^= RuleSummaryMask::AFFECTS_LAYOUT.bits();
    assert!(!StyleRules::validate(&forged));
}

#[test]
fn style_rules_zero_reserve_on_invalid_and_rejects_container_display_contents() {
    let mut out = Vec::new();
    let bad_contents = StyleRules::new(vec![StyleRule::container(
        ContainerQuery::min_width(300),
        RowPatch::new().display(Display::Contents),
    )]);
    assert!(!bad_contents.write_words(&mut out));
    assert_eq!(out.capacity(), 0, "invalid StyleRules must not reserve output buffer");

    // > 4 container atoms rejected with 0 reserve.
    let mut pred = RulePredicate::default();
    for i in 0..5u16 {
        pred.containers.push(ContainerAtom::unnamed(ContainerQuery::min_width(100 + i)));
    }
    let bad_many = StyleRules::new(vec![StyleRule::new(pred, RowPatch::new().opacity(0.5))]);
    assert!(!bad_many.write_words(&mut out));
    assert_eq!(out.capacity(), 0);

    // Invalid attr key rejected with 0 reserve.
    let bad_attr = StyleRules::new(vec![StyleRule::new(
        RulePredicate::default().with_attr(AttrMatch::exists("BAD_UPPER")),
        RowPatch::new().opacity(0.5),
    )]);
    assert!(!bad_attr.write_words(&mut out));
    assert_eq!(out.capacity(), 0);
}

#[test]
fn style_rules_walks_child_resources() {
    let fake_res = ResourceId(0x0001_0007);
    let mut p = RowPatch::new();
    p.set_res_id(Visual::BACKGROUND_FILL, fake_res);
    let rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p)]);
    let mut words = Vec::new();
    assert!(rules.write_words(&mut words));
    let mut found = Vec::new();
    StyleRules::child_resources(&words, &mut |rid| found.push(rid));
    assert_eq!(found, vec![fake_res]);
}

#[test]
fn node_selectors_round_trip_and_zero_reserve_on_invalid() {
    let sel = NodeSelectors::new()
        .with_group_name("card")
        .with_peer_name("toggle")
        .with_data_flag("open")
        .with_data_attr("variant", "primary");
    let mut words = Vec::new();
    assert!(sel.write_words(&mut words));
    assert!(NodeSelectors::validate(&words));

    let view = NodeSelectorsView::from_slice(&words);
    assert_eq!(view.group_name(), Some("card"));
    assert_eq!(view.group_name_key(), Some(Key64::of("card")));
    assert_eq!(view.peer_name(), Some("toggle"));
    assert_eq!(view.peer_name_key(), Some(Key64::of("toggle")));
    assert!(view.matches_attr(Key64::of("open"), None));
    assert!(view.matches_attr(Key64::of("variant"), Some(Key64::of("primary"))));
    assert!(!view.matches_attr(Key64::of("variant"), Some(Key64::of("ghost"))));

    // Zero-reserve on invalid group name.
    let mut bad_out = Vec::new();
    let bad = NodeSelectors::new().with_group_name("123-invalid");
    assert!(!bad.write_words(&mut bad_out));
    assert_eq!(bad_out.capacity(), 0);

    // Reject non-zero trailing padding byte on ingress.
    let mut corrupt = words.clone();
    let last = corrupt.last_mut().unwrap();
    *last |= 0xFF00_0000;
    assert!(!NodeSelectors::validate(&corrupt));
}

#[test]
fn media_query_extensions_print_orientation_contrast_forced_colors() {
    assert_eq!(core::mem::size_of::<MediaQuery>(), 8);
    let env_print = MediaEnv {
        width_pt: 800.0,
        height_pt: 1000.0,
        is_print: true,
        contrast: MediaContrastPref::More,
        forced_colors: true,
        ..MediaEnv::default()
    };
    let q = MediaQuery::print()
        .and_orientation(MediaOrientation::Portrait)
        .and_contrast(MediaContrast::More)
        .and_forced_colors(true);
    assert!(q.is_valid());
    assert!(q.matches(&env_print));
    assert!(!q.matches(&MediaEnv::default()));
    assert!(!MediaQuery::print().and_not_print().is_valid());
    assert!(MediaQuery::not_print().matches(&MediaEnv::default()));
    assert!(!MediaQuery::not_print().matches(&env_print));

    // Round-trip through Responsive::pack_media_query / unpack_media_query.
    let (w0, w1) = crate::tables::Responsive::pack_media_query(q);
    assert_eq!(crate::tables::Responsive::unpack_media_query(w0, w1), Some(q));
}

#[test]
fn layer_rank_ordering_covers_all_axes_and_state_tiers() {
    let p_m = RulePredicateView { media: Some(MediaQuery::min_width(640)), ..RulePredicateView::EMPTY };
    let p_cq = RulePredicateView {
        container_count: 1,
        ..RulePredicateView::EMPTY
    };
    let p_mcq = RulePredicateView {
        media: Some(MediaQuery::min_width(640)),
        container_count: 1,
        ..RulePredicateView::EMPTY
    };
    let p_hover = RulePredicateView {
        self_mask: InteractionState::HOVER,
        ..RulePredicateView::EMPTY
    };
    let p_md_hover = RulePredicateView {
        media: Some(MediaQuery::min_width(768)),
        self_mask: InteractionState::HOVER,
        ..RulePredicateView::EMPTY
    };
    let p_cq_hover = RulePredicateView {
        container_count: 1,
        self_mask: InteractionState::HOVER,
        ..RulePredicateView::EMPTY
    };
    let p_disabled = RulePredicateView {
        self_mask: InteractionState::DISABLED,
        ..RulePredicateView::EMPTY
    };
    assert!(p_m.layer_rank() < p_cq.layer_rank());
    assert!(p_cq.layer_rank() < p_mcq.layer_rank());
    assert!(p_mcq.layer_rank() < p_hover.layer_rank());
    assert!(p_hover.layer_rank() < p_md_hover.layer_rank());
    assert!(p_md_hover.layer_rank() < p_cq_hover.layer_rank());
    assert!(p_cq_hover.layer_rank() < p_disabled.layer_rank());
    let _ = ColorRgba::WHITE;
    let _ = Layout::DISPLAY;
}

#[test]
fn wire_rejects_reserved_data_nv_keys_group_bits_in_targets_and_empty_media() {
    crate::tables::register_core_tables();
    // 1. Reserved `data-nv` / `data-nv-*` namespace rejected at ingress for both NodeSelectors and StyleRules.
    for bad_key in ["nv", "nv-id", "nv-theme", "nv-overlay", "nv-anchor-name"] {
        assert!(!is_valid_data_attr_key(bad_key), "must reject reserved key {bad_key}");
        let mut out = Vec::new();
        let bad_sel = NodeSelectors::new().with_data_attr(bad_key, "x");
        assert!(!bad_sel.write_words(&mut out));
        assert!(out.is_empty());

        let mut p = RowPatch::new();
        p.set(Visual::OPACITY, 0.5_f32);
        let bad_rule = StyleRules::new(vec![StyleRule::new(
            RulePredicate::default().with_attr(AttrMatch::equals(bad_key, "x")),
            p,
        )]);
        assert!(!bad_rule.write_words(&mut out));
        assert!(out.is_empty());
    }
    assert!(is_valid_data_attr_key("nvme"));
    assert!(is_valid_data_attr_key("state"));

    // 2. GROUP_MASK bits rejected inside `group.state`, `peer.state`, and `has_child.state`.
    let mut patch = RowPatch::new();
    patch.set(Visual::OPACITY, 0.5_f32);
    let mut out = Vec::new();
    for bad_pred in [
        RulePredicate::default().with_group(TargetStateMatch::unnamed(InteractionState::GROUP_HOVER)),
        RulePredicate::default().with_peer(TargetStateMatch::unnamed(InteractionState::GROUP_ACTIVE)),
        RulePredicate::default().with_has_child(HasChildPredicate::state(InteractionState::GROUP_OPEN, true)),
        // 3. Empty MediaQuery rejected under HDR_HAS_MEDIA.
        RulePredicate::media(MediaQuery::EMPTY),
    ] {
        let rules = StyleRules::new(vec![StyleRule::new(bad_pred, patch.clone())]);
        assert!(!rules.write_words(&mut out), "must reject invalid predicate {rules:?}");
        assert!(out.is_empty(), "zero-reserve-on-invalid violated");
    }

    // Also verify forged wire words with HDR_HAS_MEDIA + MediaQuery::EMPTY fail `StyleRules::validate`.
    let valid_rules = StyleRules::new(vec![StyleRule::media(MediaQuery::min_width(640), patch)]);
    let mut words = Vec::new();
    assert!(valid_rules.write_words(&mut words));
    assert!(StyleRules::validate(&words));
    // Word layout: [0]=count, [1]=summary_mask, [2]=hdr, [3]=mq.w0, [4]=mq.w1
    words[3] = 0;
    words[4] = 0;
    assert!(!StyleRules::validate(&words), "forged empty MediaQuery must fail validation");
}

#[test]
fn per_rule_state_summary_bits_isolate_media_layout_from_paint_only_hover() {
    crate::tables::register_core_tables();
    let mut p_w = RowPatch::new();
    p_w.set(Layout::WIDTH, nativeview_store::Length::points(256.0));
    let mut p_bg = RowPatch::new();
    p_bg.set(Visual::BACKGROUND, nativeview_store::Rgba::rgb(37, 99, 235));
    let rules = StyleRules::new(vec![
        StyleRule::media(MediaQuery::min_width(768), p_w),
        StyleRule::state(InteractionState::HOVER, p_bg),
    ]);
    let mut words = Vec::new();
    assert!(rules.write_words(&mut words));
    let view = StyleRulesView::from_slice(&words);
    let sm = view.summary_mask();
    assert!(sm.contains(RuleSummaryMask::HAS_MEDIA));
    assert!(sm.contains(RuleSummaryMask::HAS_SELF_STATE));
    assert!(sm.contains(RuleSummaryMask::AFFECTS_LAYOUT));
    assert!(sm.contains(RuleSummaryMask::AFFECTS_VISUAL));
    // Crucial: neither rule is BOTH state-predicated AND layout/box/transform/stacking/scroll!
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_LAYOUT));
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_BOX));
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_TRANSFORM));
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_STACKING));
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_SCROLL));
    assert!(!sm.contains(RuleSummaryMask::HAS_STATE_FACTS));
}

#[test]
fn cascade_sub_order_normalizes_group_and_orders_compounds_above_subsets() {
    let p_self_grp = RulePredicateView {
        self_mask: InteractionState::GROUP_HOVER,
        ..RulePredicateView::EMPTY
    };
    let p_rel_grp = RulePredicateView {
        group: Some(TargetStateMatchView {
            name_key: Key64(0),
            name: None,
            state: InteractionState::HOVER,
        }),
        ..RulePredicateView::EMPTY
    };
    assert_eq!(p_self_grp.layer_rank(), p_rel_grp.layer_rank());
    assert_eq!(p_self_grp.cascade_sub_order(), p_rel_grp.cascade_sub_order());

    let p_hover = RulePredicateView {
        self_mask: InteractionState::HOVER,
        ..RulePredicateView::EMPTY
    };
    let p_peer_hover = RulePredicateView {
        self_mask: InteractionState::HOVER,
        peer: Some(TargetStateMatchView {
            name_key: Key64(0),
            name: None,
            state: InteractionState::CHECKED,
        }),
        ..RulePredicateView::EMPTY
    };
    let p_attr_hover = RulePredicateView {
        self_mask: InteractionState::HOVER,
        attr_count: 1,
        ..RulePredicateView::EMPTY
    };
    let p_has_hover = RulePredicateView {
        self_mask: InteractionState::HOVER,
        has_child: Some(HasChildPredicateView {
            state: InteractionState::DISABLED,
            attr: None,
            direct_only: true,
        }),
        ..RulePredicateView::EMPTY
    };
    assert_eq!(p_hover.layer_rank(), p_peer_hover.layer_rank());
    assert_eq!(p_hover.layer_rank(), p_attr_hover.layer_rank());
    assert_eq!(p_hover.layer_rank(), p_has_hover.layer_rank());
    assert!(p_hover.cascade_sub_order() < p_peer_hover.cascade_sub_order());
    assert!(p_peer_hover.cascade_sub_order() < p_attr_hover.cascade_sub_order());
    assert!(p_attr_hover.cascade_sub_order() < p_has_hover.cascade_sub_order());
}
