use nativeview_abi::Key64;
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{
    ChangeSet, FlatResource, Length, NodeId, NodeStore, NvTable, Rgba, RowPatch, RowPatchView,
    ValidatedWords,
};

use crate::interaction::{CursorKind, InteractionState};
use crate::layout_ext::{GridSingleTrack, GridTrack};
use crate::media::MediaQuery;
use crate::paint::{BackgroundFill, GradientStop};
use crate::style_ext::StylePatchExt;

use super::*;

#[test]
fn all_core_tables_fit_32_words_and_register_cleanly() {
    register_core_tables();
    let mut keys = std::collections::BTreeSet::new();
    for d in CORE_TABLE_DESCS {
        assert!(
            d.words() <= nativeview_abi::table::MAX_TABLE_WORDS,
            "table `{}` has {} words (> 32)",
            d.name,
            d.words()
        );
        assert_eq!(d.word_effects.len(), d.defaults.len());
        assert!(
            nativeview_store::slot_of(d.key).is_some(),
            "`{}` is not registered by register_core_tables",
            d.name
        );
        assert!(keys.insert(d.key), "`{}` is listed twice in CORE_TABLE_DESCS", d.name);
    }
    // Visual visibility + corner_curve must be paint-only and share one word (0 extra words).
    let vis_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "visibility")
        .unwrap();
    let cc_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "corner_curve")
        .unwrap();
    let cs_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "color_scheme")
        .unwrap();
    assert_eq!(vis_field.effects, nativeview_abi::table::effect::PAINT);
    assert_eq!(cc_field.effects, nativeview_abi::table::effect::PAINT);
    assert_eq!(cs_field.effects, nativeview_abi::table::effect::PAINT);
    assert_eq!(cc_field.word, vis_field.word, "corner_curve must share word with visibility");
    assert_eq!(cs_field.word, vis_field.word, "color_scheme must share word with visibility");
    let ox_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "overflow_x")
        .unwrap();
    let bs_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "border_style")
        .unwrap();
    assert_eq!(bs_field.word, ox_field.word, "border_style must share W7 with overflow_x (0 extra words)");
    assert_eq!(
        bs_field.effects,
        nativeview_abi::table::effect::LAYOUT | nativeview_abi::table::effect::PAINT
    );
    for name in [
        "corner_shape",
        "outline_style",
        "corners_logical",
        "corner_radius_mode",
        "border_corner_join",
    ] {
        let f = Visual::DESC.fields.iter().find(|f| f.name == name).unwrap();
        assert_eq!(f.word, vis_field.word, "{name} must share W8 with visibility (0 extra words)");
        assert_eq!(f.effects, nativeview_abi::table::effect::PAINT);
    }
    let bcj_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "border_corner_join")
        .unwrap();
    assert_eq!(bcj_field.shift, 13, "border_corner_join must pack into W8 bit 13");
    assert_eq!(bcj_field.bits, 1, "border_corner_join must occupy exactly 1 bit");
    let iso_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "isolation")
        .unwrap();
    let blend_field = Visual::DESC
        .fields
        .iter()
        .find(|f| f.name == "mix_blend_mode")
        .unwrap();
    assert_eq!(blend_field.word, iso_field.word, "mix_blend_mode must share W5 with isolation (0 extra words)");
    assert_eq!(blend_field.effects, nativeview_abi::table::effect::COMPOSITE);
    assert_eq!(
        Visual::DESC.word_effects[iso_field.word as usize],
        nativeview_abi::table::effect::COMPOSITE
    );
    assert_eq!(Visual::DESC.words(), 21, "Visual must be exact 21 words (+1 for text_highlights)");
    assert_eq!(
        Visual::DESC.word_effects[vis_field.word as usize],
        nativeview_abi::table::effect::PAINT
    );
    // Scroll overscroll_behavior_{x,y} and overflow_anchor must pack into Word 2 (PAINT, 0 extra words).
    // Layout::container_type packs into the bitfield word alongside display/position/direction.
    assert_eq!(Layout::DESC.defaults.len(), LAYOUT_WORDS);
    assert_eq!(GridLayout::DESC.defaults.len(), 5);
    assert_eq!(Layout::CONTAINER_TYPE.word(), Layout::DIRECTION.word());
    assert_eq!(Layout::SCROLL_SNAP_ALIGN.word(), Layout::SCROLL_SNAP_STOP.word());
    assert_eq!(Responsive::DESC.defaults.len(), 12);
    assert_eq!(Overlay::DESC.words(), 9);
    assert_eq!(Scroll::DESC.defaults.len(), 16);
    let sb_word = Scroll::DESC
        .fields
        .iter()
        .find(|f| f.name == "scrollbars")
        .unwrap()
        .word;
    for name in [
        "overscroll_behavior_x",
        "overscroll_behavior_y",
        "overflow_anchor",
    ] {
        let f = Scroll::DESC.fields.iter().find(|f| f.name == name).unwrap();
        assert_eq!(f.word, sb_word, "{name} must share Word 2 with scrollbars");
        assert_eq!(f.effects, nativeview_abi::table::effect::PAINT);
        assert_eq!(
            Scroll::DESC.word_effects[f.word as usize],
            nativeview_abi::table::effect::PAINT
        );
    }
    let paging_word = Scroll::DESC
        .fields
        .iter()
        .find(|f| f.name == "paging")
        .unwrap()
        .word;
    for name in [
        "maintain_visible_content_position",
        "maintain_min_index",
        "keyboard_dismiss_mode",
        "scroll_snap_axis",
        "scroll_snap_strictness",
    ] {
        let f = Scroll::DESC.fields.iter().find(|f| f.name == name).unwrap();
        assert_eq!(f.word, paging_word, "{name} must share Word 3 with paging");
        assert_eq!(f.effects, nativeview_abi::table::effect::COMPOSITE);
        assert_eq!(
            Scroll::DESC.word_effects[f.word as usize],
            nativeview_abi::table::effect::COMPOSITE
        );
    }
}

#[test]
fn core_tables_roundtrip_through_nv02_wire() {
    register_core_tables();
    let mut src = NodeStore::new();
    src.set_realization_order(core_realization_order());
    let mut tx = src.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);

    tx.edit::<Layout>(n)
        .width(Length::points(320.0))
        .height(Length::percent(50.0))
        .flex_direction(FlexDirection::Row)
        .align_self(AlignSelf::Center)
        .padding_inline_logical(true)
        .container_type(ContainerType::InlineSize);
    tx.edit::<GridLayout>(n)
        .template_columns(Some(&GridTracks::new(vec![
            GridTrack::Px(100.0),
            GridTrack::Fr(1.0),
        ])));
    tx.edit::<GridItem>(n)
        .column_start(GridLine::Line(1))
        .column_end(GridLine::Span(2));
    tx.edit::<Visual>(n)
        .background(Rgba::rgb(20, 30, 40))
        .opacity(0.75)
        .visibility(Visibility::Hidden)
        .corner_curve(CornerCurve::Continuous)
        .color_scheme(ColorSchemeHint::Dark)
        .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
            0.0,
            4.0,
            12.0,
            Rgba::new(0, 0, 0, 64),
        )])))
        .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
            90.0,
            vec![
                GradientStop::new(0.0, nativeview_abi::ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, nativeview_abi::ColorRgba::rgb(0, 0, 255)),
            ],
        ))));
    tx.edit::<Typography>(n)
        .font_size(20.0)
        .font_weight(700)
        .font_family(Some(&nativeview_store::TextRes::from("Inter")));
    tx.edit::<TextContent>(n).text("Hello NV02");
    tx.edit::<Transform>(n).translate_x(12.0).rotate_deg(15.0);
    tx.edit::<Responsive>(n)
        .style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(MediaQuery::min_width(768), RowPatch::new().opacity(0.5)),
            StyleRule::container(
                crate::container::ContainerQuery::min_width(480),
                RowPatch::new().opacity(0.8),
            ),
            StyleRule::state(InteractionState::HOVER, RowPatch::new().opacity(0.9)),
        ])))
        .selector_meta(Some(
            &NodeSelectors::new()
                .with_group_name("card")
                .with_data_attr("state", "open"),
        ));
    tx.edit::<Interaction>(n)
        .listen(InteractionEvent::Press)
        .listen(InteractionEvent::PointerDown)
        .cursor(CursorKind::Pointer)
        .is_peer(true)
        .tab_index(Some(-1));
    tx.edit::<Accessibility>(n)
        .role(Some(AriaRole::Button))
        .has_popup(Some(AriaHasPopup::Listbox))
        .current(Some(AriaCurrent::Page))
        .label("Submit")
        .value_now(Some(42.0))
        .relations(Some(&AriaRelations {
            controls: "panel-1".into(),
            owns: "cell-1 cell-2".into(),
            ..Default::default()
        }));
    tx.edit::<DebugId>(n).test_id("submit-btn").id("btn-1");
    tx.edit::<Scroll>(n)
        .axes(ScrollAxes::Vertical)
        .overscroll_behavior_x(OverscrollBehavior::Contain)
        .overscroll_behavior_y(OverscrollBehavior::None)
        .overflow_anchor(OverflowAnchor::None)
        .keyboard_dismiss_mode(KeyboardDismissMode::Interactive)
        .set_maintain_visible_content_position(Some(
            MaintainVisibleContentPosition::new(2).autoscroll_to_top_threshold(12.0),
        ))
        .virtual_total_height(Some(4000.0));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&src, &changes, &mut wire);

    let mut dst = NodeStore::replica();
    dst.set_realization_order(core_realization_order());
    let mut dec = WireDecoder::default();
    let mut dst_tx = dst.tx();
    dec.apply(&mut dst_tx, &wire).expect("NV02 decode");
    let mut dst_changes = ChangeSet::default();
    dst_tx.commit_into(&mut dst_changes);

    let l = dst.try_row::<Layout>(n).unwrap();
    assert_eq!(l.width(), Length::points(320.0));
    assert_eq!(l.height(), Length::percent(50.0));
    assert_eq!(l.align_self(), AlignSelf::Center);
    assert!(l.padding_inline_logical());
    assert_eq!(l.container_type(), ContainerType::InlineSize);

    let v = dst.try_row::<Visual>(n).unwrap();
    assert_eq!(v.background(), Rgba::rgb(20, 30, 40));
    assert_eq!(v.opacity(), 0.75);
    assert_eq!(v.visibility(), Visibility::Hidden);
    assert_eq!(v.corner_curve(), CornerCurve::Continuous);
    assert_eq!(v.color_scheme(), ColorSchemeHint::Dark);
    // 1. BoxShadows exact field equality
    let shadows = dst.resource::<BoxShadows>(v.box_shadows()).unwrap();
    assert_eq!(shadows.len(), 1);
    let sh0 = shadows.get(0).unwrap();
    assert_eq!(sh0.offset_x, 0.0);
    assert_eq!(sh0.offset_y, 4.0);
    assert_eq!(sh0.blur_radius, 12.0);
    assert_eq!(sh0.spread_radius, 0.0);
    assert_eq!(sh0.color, Rgba::new(0, 0, 0, 64), "rgba(0,0,0,0.25) -> alpha 64");
    assert!(!sh0.inset);
    // DoubleEndedIterator on IndexedViewIter supports reverse CSS shadow iteration.
    let multi = BoxShadows::new(vec![
        BoxShadow::new(1.0, 0.0, 0.0, Rgba::rgb(1, 0, 0)),
        BoxShadow::new(2.0, 0.0, 0.0, Rgba::rgb(2, 0, 0)),
        BoxShadow::new(3.0, 0.0, 0.0, Rgba::rgb(3, 0, 0)),
    ]);
    let mut mw = Vec::new();
    assert!(multi.write_words(&mut mw));
    let mv = BoxShadows::view(ValidatedWords::try_new(&mw).unwrap());
    let rev_x: Vec<f32> = mv.iter().rev().map(|s| s.offset_x).collect();
    assert_eq!(rev_x, vec![3.0, 2.0, 1.0]);

    // 2. GridTracks exact field equality
    let gl = dst.try_row::<GridLayout>(n).unwrap();
    let cols = dst.resource::<GridTracks>(gl.template_columns()).unwrap();
    assert_eq!(
        cols.iter().collect::<Vec<_>>(),
        vec![
            GridTrackView::Single(GridSingleTrack::Px(100.0)),
            GridTrackView::Single(GridSingleTrack::Fr(1.0)),
        ]
    );

    // 3. BackgroundFillRes exact field equality
    let bg_fill = dst
        .resource::<BackgroundFillRes>(v.background_fill())
        .unwrap();
    assert_eq!(
        bg_fill.to_owned(),
        BackgroundFill::linear(
            90.0,
            vec![
                GradientStop::new(0.0, nativeview_abi::ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, nativeview_abi::ColorRgba::rgb(0, 0, 255)),
            ],
        )
    );

    // 4. Unified StyleRules & NodeSelectors exact field equality
    let resp = dst.try_row::<Responsive>(n).unwrap();
    let rules: Vec<_> = dst
        .resource::<StyleRules>(resp.style_rules())
        .unwrap()
        .iter()
        .collect();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[0].predicate.media, Some(MediaQuery::min_width(768)));
    assert_eq!(rules[0].patch.get_prop(Visual::OPACITY), Some(0.5));
    assert_eq!(
        rules[1].predicate.containers[0].unwrap().query,
        crate::container::ContainerQuery::min_width(480)
    );
    assert_eq!(rules[1].patch.get_prop(Visual::OPACITY), Some(0.8));
    assert_eq!(rules[2].predicate.self_mask, InteractionState::HOVER);
    assert_eq!(rules[2].patch.get_prop(Visual::OPACITY), Some(0.9));
    let sel = dst.resource::<NodeSelectors>(resp.selector_meta()).unwrap();
    assert_eq!(sel.group_name(), Some("card"));
    assert!(sel.matches_attr(Key64::of("state"), Some(Key64::of("open"))));

    let typo = dst.try_row::<Typography>(n).unwrap();
    assert!(typo.is_font_size_explicit());
    assert!(typo.is_font_weight_explicit());
    assert!(typo.is_font_family_explicit());
    assert!(!typo.is_color_explicit());
    assert_eq!(typo.font_size(), 20.0);
    assert_eq!(typo.font_weight(), 700);
    assert_eq!(dst.text_res(typo.font_family()), "Inter");

    let tc = dst.try_row::<TextContent>(n).unwrap();
    assert_eq!(tc.text(), "Hello NV02");

    // 6. Interaction 5-word exact field equality
    let ia = dst.try_row::<Interaction>(n).unwrap();
    assert_eq!(ia.cursor(), CursorKind::Pointer);
    assert!(ia.is_peer());
    assert_eq!(ia.tab_index(), Some(-1));

    // 7. AriaRelations exact field equality
    let a11y = dst.try_row::<Accessibility>(n).unwrap();
    assert_eq!(a11y.role(), Some(AriaRole::Button));
    assert_eq!(a11y.has_popup(), Some(AriaHasPopup::Listbox));
    assert_eq!(a11y.current(), Some(AriaCurrent::Page));
    assert_eq!(AriaCurrent::parse("PAGE"), Some(AriaCurrent::Page));
    assert_eq!(AriaCurrent::parse("step"), Some(AriaCurrent::Step));
    assert_eq!(AriaCurrent::parse("false"), None);
    assert_eq!(a11y.label(), "Submit");
    assert_eq!(a11y.value_now(), Some(42.0));
    let rel = dst.resource::<AriaRelations>(a11y.relations()).unwrap();
    assert_eq!(
        rel.to_owned(),
        AriaRelations {
            controls: "panel-1".into(),
            owns: "cell-1 cell-2".into(),
            ..Default::default()
        }
    );

    let sc = dst.try_row::<Scroll>(n).unwrap();
    assert_eq!(sc.axes(), ScrollAxes::Vertical);
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(sc.overscroll_behavior_y(), OverscrollBehavior::None);
    assert_eq!(sc.overflow_anchor(), OverflowAnchor::None);
    assert_eq!(sc.keyboard_dismiss_mode(), KeyboardDismissMode::Interactive);
    assert_eq!(
        sc.maintain_visible_content_position_config(),
        Some(MaintainVisibleContentPosition::new(2).autoscroll_to_top_threshold(12.0))
    );

    // Primary slot derived uniformly from RealizationOrder (TextContent beats non-realizing modifiers).
    assert_eq!(dst.primary_slot(n), TextContent::slot());
}

#[test]
fn resource_validators_reject_truncated_and_corrupt_inputs() {
    let empty: &[u32] = &[];
    assert!(!GridTracks::validate(empty));
    assert!(!BoxShadows::validate(empty));
    assert!(!BackgroundFillRes::validate(empty));
    assert!(!StyleRules::validate(empty));
    assert!(!NodeSelectors::validate(empty));
    assert!(!AriaRelations::validate(empty));

    // Oversized length prefix & bad discriminants
    let huge = [0x7FFF_FFFFu32];
    assert!(!GridTracks::validate(&huge));
    assert!(!BoxShadows::validate(&huge));
    assert!(!StyleRules::validate(&huge));
    assert!(!NodeSelectors::validate(&huge));
    assert!(!BackgroundFillRes::validate(&[99, 0]));
    // Invalid UTF-8 in AriaRelations
    assert!(!AriaRelations::validate(&[1, 0, 0, 0, 0x0000_00FF]));

    // Hostile valid StyleRules with two 20-table HOVER rules (40 distinct synthetic TableKeys)
    // must validate AND merge via `visit_state_style_rules_in_cascade` without panicking!
    let make_20_patch = |base_key: u64| -> Vec<u32> {
        let mut w = vec![20u32];
        for i in 0..20u64 {
            let k = nativeview_abi::Key64(base_key + i);
            w.extend_from_slice(&[k.lo(), k.hi(), 1, 0, u32::MAX, i as u32]);
        }
        w
    };
    let p1 = make_20_patch(0x1000);
    let p2 = make_20_patch(0x2000);
    let mut sr_words = vec![2u32, RuleSummaryMask::HAS_SELF_STATE.bits()];
    sr_words.push(1 << 4); // HDR_HAS_SELF_STATE
    sr_words.push(InteractionState::HOVER.bits());
    sr_words.push(p1.len() as u32);
    sr_words.extend_from_slice(&p1);
    sr_words.push(1 << 4); // HDR_HAS_SELF_STATE
    sr_words.push(InteractionState::HOVER.bits());
    sr_words.push(p2.len() as u32);
    sr_words.extend_from_slice(&p2);
    let sr_vw = ValidatedWords::<StyleRules>::try_new(&sr_words).expect("valid 2x20 StyleRules");
    let mut merged = RowPatch::new();
    crate::interaction::visit_state_style_rules_in_cascade(
        StyleRules::view(sr_vw),
        InteractionState::HOVER,
        |patch| merged.merge_view(patch),
    );
    assert_eq!(merged.table_count(), 40);
    let _ = RowPatchView::from_words(&p1).unwrap();
}

#[test]
fn scroll_keyboard_dismiss_mode_defaults_and_roundtrips() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut replica = NodeStore::replica();
    replica.set_realization_order(core_realization_order());

    let mut wire = Vec::new();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Scroll>(n).axes(ScrollAxes::Vertical);
        let mut c = ChangeSet::default();
        tx.commit_into(&mut c);
        enc.encode(&store, &c, &mut wire);
        n
    };
    {
        let mut rtx = replica.tx();
        dec.apply(&mut rtx, &wire).expect("initial NV02 decode");
        let mut rc = ChangeSet::default();
        rtx.commit_into(&mut rc);
    }
    assert_eq!(
        store.row::<Scroll>(n).keyboard_dismiss_mode(),
        KeyboardDismissMode::None
    );
    assert_eq!(
        replica.row::<Scroll>(n).keyboard_dismiss_mode(),
        KeyboardDismissMode::None
    );

    for mode in [
        KeyboardDismissMode::OnDrag,
        KeyboardDismissMode::Interactive,
        KeyboardDismissMode::None,
    ] {
        let mut tx = store.tx();
        tx.edit::<Scroll>(n).keyboard_dismiss_mode(mode);
        let mut c = ChangeSet::default();
        tx.commit_into(&mut c);
        assert_eq!(store.row::<Scroll>(n).keyboard_dismiss_mode(), mode);

        wire.clear();
        enc.encode(&store, &c, &mut wire);
        let mut rtx = replica.tx();
        dec.apply(&mut rtx, &wire).expect("NV02 decode");
        let mut rc = ChangeSet::default();
        rtx.commit_into(&mut rc);
        assert_eq!(replica.row::<Scroll>(n).keyboard_dismiss_mode(), mode);
    }
}
