use super::*;

#[test]
fn non_bitmask_standalone_modifiers_are_protected_on_apply_and_clear_without_detach() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let standalone_shadow = BoxShadow::new(1.0, 2.0, 3.0, Rgba::BLACK);
    let standalone_fill = BackgroundFill::Solid(ColorRgba::rgb(0, 200, 0));
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).flex_wrap(FlexWrap::Wrap);
        tx.edit::<Visual>(n)
            .overflow_x(Overflow::Scroll)
            .overflow_y(Overflow::Hidden)
            .box_shadows(Some(&BoxShadows(Arc::from([standalone_shadow]))))
            .background_fill(Some(&BackgroundFillRes(standalone_fill.clone())));
        tx.edit::<Typography>(n)
            .font_family(Some(&nativeview_store::TextRes::from("Mono")))
            .line_height(Length::points(22.0))
            .letter_spacing(1.5)
            .font_weight(700)
            .font_style(FontStyle::Italic)
            .text_align(TextAlign::Right)
            .white_space(WhiteSpace::NoWrap)
            .overflow_wrap(OverflowWrap::BreakWord)
            .text_decoration(TextDecoration::UNDERLINE)
            .user_select(UserSelect::None);
        tx.edit::<Scroll>(n)
            .axes(ScrollAxes::Both)
            .scrollbars(Scrollbars::Always)
            .overscroll_behavior_x(OverscrollBehavior::Contain)
            .overscroll_behavior_y(OverscrollBehavior::None)
            .overflow_anchor(OverflowAnchor::None);
        tx.edit::<Interaction>(n)
            .cursor(CursorKind::Pointer)
            .capture_mode(PointerCaptureMode::OnPrimaryDown)
            .pointer_events(Some(PointerEvents::None));
        tx.commit_into(&mut changes);
        n
    };

    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(
        OVERRIDE_FLEX_WRAP
            | OVERRIDE_OVERFLOW_X
            | OVERRIDE_OVERFLOW_Y
            | OVERRIDE_BOX_SHADOWS
            | OVERRIDE_BACKGROUND_FILL
            | OVERRIDE_FONT_FAMILY
            | OVERRIDE_LINE_HEIGHT
            | OVERRIDE_LETTER_SPACING
            | OVERRIDE_FONT_WEIGHT
            | OVERRIDE_FONT_STYLE
            | OVERRIDE_TEXT_ALIGN
            | OVERRIDE_WHITE_SPACE
            | OVERRIDE_OVERFLOW_WRAP
            | OVERRIDE_TEXT_DECORATION
            | OVERRIDE_USER_SELECT
            | OVERRIDE_SCROLLBARS
            | OVERRIDE_OVERSCROLL_X
            | OVERRIDE_OVERSCROLL_Y
            | OVERRIDE_OVERFLOW_ANCHOR
            | OVERRIDE_CURSOR
            | OVERRIDE_CAPTURE_MODE
            | OVERRIDE_POINTER_EVENTS
            | OVERRIDE_STYLE_RULES,
    );

    let s = TypedStyle::new()
        .flex_wrap(FlexWrap::NoWrap)
        .overflow_x(Overflow::Visible)
        .overflow_y(Overflow::Auto)
        .box_shadows(vec![BoxShadow::new(9.0, 9.0, 9.0, Rgba::rgb(255, 0, 0))])
        .background_fill(BackgroundFill::Solid(ColorRgba::rgb(255, 0, 0)))
        .font_family("Sans")
        .line_height_px(14.0)
        .letter_spacing(-0.25)
        .font_weight(400)
        .font_style(FontStyle::Normal)
        .text_align(TextAlign::Left)
        .white_space(WhiteSpace::Normal)
        .overflow_wrap(OverflowWrap::Normal)
        .text_decoration(TextDecoration::empty())
        .user_select(UserSelect::Text)
        .scrollbar_none()
        .overscroll_behavior_x(OverscrollBehavior::Auto)
        .overscroll_behavior_y(OverscrollBehavior::Auto)
        .overflow_anchor(OverflowAnchor::Auto)
        .cursor(CursorKind::Text)
        .capture_mode(PointerCaptureMode::None)
        .pointer_events(PointerEvents::Auto)
        .on_hover_with(|p| p.opacity(0.5))
        .at_with(MediaQuery::compact(), |p| p.padding(4.0))
        .at_container_with(ContainerQuery::min_width(200), |p| p.gap(8.0));

    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    // Clear completely: tables with non-bitmask overrides MUST NOT detach or lose standalone values!
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }

    let lay = store.try_row::<Layout>(node).expect("Layout must stay attached");
    assert_eq!(lay.flex_wrap(), FlexWrap::Wrap);
    let vis = store.try_row::<Visual>(node).expect("Visual must stay attached");
    assert_eq!(vis.overflow_x(), Overflow::Scroll);
    assert_eq!(vis.overflow_y(), Overflow::Hidden);
    let shadows_view = store
        .resource::<BoxShadows>(vis.box_shadows())
        .expect("shadows");
    assert_eq!(shadows_view.len(), 1);
    assert_eq!(shadows_view.get(0), Some(standalone_shadow));
    assert_eq!(
        store
            .resource::<BackgroundFillRes>(vis.background_fill())
            .expect("fill")
            .to_owned(),
        standalone_fill
    );
    let typo = store.try_row::<Typography>(node).expect("Typography must stay attached");
    assert_eq!(store.text_res(typo.font_family()), "Mono");
    assert_eq!(typo.line_height(), Length::points(22.0));
    assert_eq!(typo.letter_spacing(), 1.5);
    assert_eq!(typo.font_weight(), 700);
    assert_eq!(typo.font_style(), FontStyle::Italic);
    assert_eq!(typo.text_align(), TextAlign::Right);
    assert_eq!(typo.white_space(), WhiteSpace::NoWrap);
    assert_eq!(typo.overflow_wrap(), OverflowWrap::BreakWord);
    assert_eq!(typo.text_decoration(), TextDecoration::UNDERLINE);
    assert_eq!(typo.user_select(), UserSelect::None);
    let sc = store.try_row::<Scroll>(node).expect("Scroll");
    assert_eq!(sc.scrollbars(), Scrollbars::Always);
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(sc.overscroll_behavior_y(), OverscrollBehavior::None);
    assert_eq!(sc.overflow_anchor(), OverflowAnchor::None);
    let inter = store.try_row::<Interaction>(node).expect("Interaction");
    assert_eq!(inter.cursor(), CursorKind::Pointer);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert_eq!(inter.pointer_events(), Some(PointerEvents::None));
    assert!(store.try_row::<Responsive>(node).is_none());
}

#[test]
fn apply_to_tx_with_prev_and_overrides_rewrites_newly_unmasked_fields_even_when_style_unchanged() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let log = Arc::new(Mutex::new(MockExtLog::default()));

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(1, 1, 1));
        tx.commit_into(&mut changes);
        n
    };

    let mut style = TypedStyle::new()
        .display_grid()
        .grid_cols(vec![GridTrack::fr(1.0), GridTrack::fr(2.0)])
        .box_shadows(vec![BoxShadow::new(0.0, 4.0, 8.0, Rgba::BLACK)]);
    {
        let ext = style.extension_mut::<MockColorExtension>();
        ext.bg_tag = 210;
        ext.log = Arc::clone(&log);
    }

    // First apply with GridLayout cols, box_shadows, and bg channel masked out.
    let mut masked = StyleOverrideMask::new();
    masked
        .mark_layout_ext(E_GRID_COLS)
        .mark_box_shadows()
        .mark_bg();
    {
        let mut tx = store.tx();
        style.apply_to_tx_with_prev_and_overrides(None, None, &mut tx, node, Some(&masked));
        tx.commit_into(&mut changes);
    }
    assert!(store.try_row::<GridLayout>(node).is_none());
    assert!(store.try_row::<Visual>(node).expect("v").box_shadows().is_none());
    assert_eq!(store.try_row::<Visual>(node).expect("v").background(), Rgba::rgb(1, 1, 1));

    // Re-apply the EXACT same `TypedStyle` (cloned, Arc::ptr_eq!) with overrides removed.
    let same_style = style.clone();
    {
        let mut tx = store.tx();
        same_style.apply_to_tx_with_prev_and_overrides(
            Some(&style),
            Some(&masked),
            &mut tx,
            node,
            None,
        );
        tx.commit_into(&mut changes);
    }
    let gl = store
        .try_row::<GridLayout>(node)
        .expect("newly unmasked GridLayout must be written");
    assert_eq!(
        store
            .resource::<GridTracks>(gl.template_columns())
            .expect("cols")
            .len(),
        2
    );
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert!(!vis.box_shadows().is_none(), "newly unmasked box_shadows must be written");
    assert_eq!(
        vis.background(),
        Rgba::rgb(210, 0, 0),
        "newly unmasked StyleExtension bg channel must be written"
    );
}

#[test]
fn typed_style_named_container_apply_merge_and_clear() {
    use nativeview_tables::container::ContainerQuery;
    use nativeview_tables::rules::StyleRules;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut merged = TypedStyle::new()
        .container_inline_size()
        .container_name("shell")
        .width(Dimension::Cqw(50.0));
    let extra = TypedStyle::new()
        .at_named_container_with("shell", ContainerQuery::min_width(480), |p| p.opacity(0.6));
    merged.merge(&extra);

    {
        let mut tx = store.tx();
        merged.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive attached");
    assert_eq!(resp.container_name(), "shell");
    let rules = store.resource::<StyleRules>(resp.style_rules()).expect("rules");
    let item = rules.iter().next().expect("named rule");
    let catom = item.predicate.containers[0].expect("container atom");
    assert_eq!(catom.name, Some("shell"));
    assert_eq!(store.row::<Layout>(node).width(), Length::cqw(50.0));

    // Clearing removes container_name and style_rules cleanly.
    {
        let mut tx = store.tx();
        merged.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive");
    assert_eq!(resp.container_name(), "");
    assert!(resp.style_rules().is_none());
}

#[test]
fn letter_spacing_and_italic_round_trip_merge_clear_and_override() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    // Positive tracking (`1.2`), negative display tracking (`-0.5`), and explicit `0.0` round-trip.
    for (val, expected) in [(1.2_f32, 1.2_f32), (-0.5, -0.5), (0.0, 0.0), (f32::NAN, 0.0)] {
        let st = TypedStyle::new().letter_spacing(val).italic();
        assert_eq!(st.letter_spacing, Some(expected));
        assert_eq!(st.font_style, Some(FontStyle::Italic));
        let mut tx = store.tx();
        st.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);

        let typo = store.try_row::<Typography>(node).expect("Typography attached");
        assert!(typo.is_letter_spacing_explicit());
        assert_eq!(typo.letter_spacing(), expected);
        assert!(typo.is_font_style_explicit());
        assert_eq!(typo.font_style(), FontStyle::Italic);
    }

    // Merge overrides letter_spacing cleanly (last writer wins).
    let base = TypedStyle::new().letter_spacing(1.2).font_weight(600);
    let over = TypedStyle::new().letter_spacing(-0.5);
    let merged = base.merged(&over);
    assert_eq!(merged.letter_spacing, Some(-0.5));
    assert_eq!(merged.font_weight, Some(600));

    // Override mask protects standalone letter_spacing during both apply and clear_diff_from.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(node).letter_spacing(2.25);
        tx.commit_into(&mut changes);
    }
    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(OVERRIDE_LETTER_SPACING);
    assert!(ov.has_any_typography_table_override());

    let styled = TypedStyle::new().letter_spacing(-0.75).font_weight(500);
    {
        let mut tx = store.tx();
        styled.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert_eq!(typo.letter_spacing(), 2.25, "override mask must preserve standalone letter_spacing");
    assert_eq!(typo.font_weight(), 500);

    {
        let mut tx = store.tx();
        styled.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    let typo = store
        .try_row::<Typography>(node)
        .expect("Typography must stay attached when letter_spacing is overridden");
    assert!(typo.is_letter_spacing_explicit());
    assert_eq!(typo.letter_spacing(), 2.25);
    assert!(!typo.is_font_weight_explicit());

    // Unmasked clear drops letter_spacing cleanly.
    {
        let mut tx = store.tx();
        let only_ls = TypedStyle::new().letter_spacing(0.8);
        only_ls.apply_to_tx(&mut tx, node);
        only_ls.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(
        store.try_row::<Typography>(node).is_none(),
        "clearing sole Typography field must detach Typography"
    );
}

#[test]
fn typed_style_element_anchoring_scope_fill_and_fallback_roundtrip() {
    use nativeview_style::OVERRIDE_ANCHOR;
    use nativeview_tables::container::AnchoredFallbackQuery;
    use nativeview_tables::rules::StyleRules;
    use nativeview_tables::tables::{
        AnchorFlags, AnchorPlacement, AnchorSizeMatch, Responsive,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let s1 = TypedStyle::new()
        .anchor_name("active-tab")
        .anchor_scope_all()
        .anchor_target("other")
        .anchor_fill_both()
        .anchor_placement(AnchorPlacement::TopStart)
        .anchor_offset(6.0)
        .anchor_flip(true)
        .anchor_shift(true)
        .on_anchor_fallback_with(AnchoredFallbackQuery::FlipBlock, |p| {
            p.bg(ColorRgba::rgb(220, 38, 38))
        });

    {
        let mut tx = store.tx();
        s1.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive row");
    assert_eq!(resp.anchor_name(), "active-tab");
    assert_eq!(resp.anchor_target(), "other");
    assert_eq!(resp.anchor_offset_px(), 6.0);
    assert_eq!(resp.anchor_placement(), AnchorPlacement::TopStart);
    assert_eq!(resp.anchor_size_match(), AnchorSizeMatch::Both);
    assert_eq!(
        resp.anchor_flags(),
        AnchorFlags::SCOPE_ALL | AnchorFlags::FLIP | AnchorFlags::SHIFT
    );
    let crules = store.resource::<StyleRules>(resp.style_rules()).unwrap();
    assert_eq!(crules.len(), 1);
    assert_eq!(
        crules.iter().next().unwrap().predicate.containers[0].unwrap().query.anchored_fallback_opt(),
        Some(AnchoredFallbackQuery::FlipBlock)
    );

    // Merge overrides individual anchor fields cleanly.
    let merged = s1.clone().merged(&TypedStyle::new().anchor_fill_width().anchor_offset(12.0));
    let ma = merged.anchor_value().unwrap();
    assert_eq!(ma.anchor_name.as_deref(), Some("active-tab"));
    assert_eq!(ma.anchor_size_match, Some(AnchorSizeMatch::Width));
    assert_eq!(ma.anchor_offset_px, Some(12.0));

    // OVERRIDE_ANCHOR_DECL protects anchor_name/SCOPE_ALL while allowing TypedStyle positioning
    // props AND preserving the existing SCOPE_ALL flag bit.
    let mut ov_decl = StyleOverrideMask::new();
    ov_decl.mark_extra(nativeview_style::OVERRIDE_ANCHOR_DECL);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("clobbered")
            .anchor_scope(false)
            .anchor_target("retargeted")
            .anchor_flip(false)
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov_decl));
        tx.commit_into(&mut changes);
    }
    let after_decl = store.row::<Responsive>(node);
    assert_eq!(after_decl.anchor_name(), "active-tab");
    assert_eq!(after_decl.anchor_target(), "retargeted");
    assert_eq!(
        after_decl.anchor_flags(),
        AnchorFlags::SCOPE_ALL | AnchorFlags::SHIFT,
        "unspecified SHIFT and masked SCOPE_ALL bits must be preserved"
    );

    // OVERRIDE_ANCHOR_POS protects positioning props while allowing anchor_name updates.
    let mut ov_pos = StyleOverrideMask::new();
    ov_pos.mark_extra(nativeview_style::OVERRIDE_ANCHOR_POS);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("renamed")
            .anchor_target("ignored")
            .anchor_shift(false)
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov_pos));
        tx.commit_into(&mut changes);
    }
    let after_pos = store.row::<Responsive>(node);
    assert_eq!(after_pos.anchor_name(), "renamed");
    assert_eq!(after_pos.anchor_target(), "retargeted");
    assert!(after_pos.anchor_flags().contains(AnchorFlags::SHIFT));

    // OVERRIDE_ANCHOR protects both declaration and positioning props.
    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(OVERRIDE_ANCHOR);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("clobbered")
            .anchor_target("clobbered-target")
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Responsive>(node).anchor_name(), "renamed");
    assert_eq!(store.row::<Responsive>(node).anchor_target(), "retargeted");

    // Clear diff resets anchor fields when unmasked.
    {
        let mut tx = store.tx();
        s1.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let cleared = store.row::<Responsive>(node);
    assert_eq!(cleared.anchor_name(), "");
    assert_eq!(cleared.anchor_target(), "");
    assert_eq!(cleared.anchor_size_match(), AnchorSizeMatch::None);
    assert_eq!(cleared.anchor_flags(), AnchorFlags::EMPTY);
}

#[test]
fn hit_outset_applies_merges_composes_axes_clears_and_respects_overrides() {
    use nativeview_tables::tables::HitOutset;
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let read = |store: &NodeStore| HitOutset::read(store, node);

    // `x` then `y` compose; huge and negative values clamp.
    let s = TypedStyle::new().hit_outset_x(6.0).hit_outset_y(1.0e6);
    assert_eq!(s.hit_outset_value(), Some(HitOutset { top: 255, right: 6, bottom: 255, left: 6 }));
    assert_eq!(TypedStyle::new().hit_outset(-3.0).hit_outset_value(), Some(HitOutset::ZERO));
    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(read(&store), HitOutset { top: 255, right: 6, bottom: 255, left: 6 });

    // A later style's outset replaces the earlier one when merged.
    let merged = s.clone().merged(&TypedStyle::new().hit_outset(4.0));
    assert_eq!(merged.hit_outset_value(), Some(HitOutset::all(4.0)));

    // Removing the outset from the next style clears the columns.
    let next = TypedStyle::new().opacity(0.9);
    {
        let mut tx = store.tx();
        s.clear_diff_from(Some(&next), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(read(&store), HitOutset::ZERO);

    // A standalone `hit_outset` override survives style apply and clear.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(node).hit_outset_top(9).hit_outset_left(9);
        tx.commit_into(&mut changes);
    }
    let mut ov = StyleOverrideMask::new();
    ov.mark_hit_outset();
    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        s.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert_eq!(read(&store), HitOutset { top: 9, right: 0, bottom: 0, left: 9 });

    // State-rule patches carry the outset too (`hover:hit-outset-*`).
    let hover = TypedStyle::new().on_hover_with(|p| p.hit_outset(8.0).hit_outset_y(2.0));
    assert!(hover != TypedStyle::new());
}

#[test]
fn scrollbars_apply_clear_merge_and_override_precedence() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    // Builders & value accessors.
    let s_none = TypedStyle::new().overflow_x(Overflow::Auto).scrollbar_none();
    let s_always = TypedStyle::new().overflow_x(Overflow::Auto).scrollbar_always();
    let s_auto = TypedStyle::new().overflow_x(Overflow::Auto).scrollbar_auto();
    assert_eq!(s_none.scrollbars_value(), Some(Scrollbars::Never));
    assert_eq!(s_always.scrollbars_value(), Some(Scrollbars::Always));
    assert_eq!(s_auto.scrollbars_value(), Some(Scrollbars::Auto));
    assert_eq!(
        TypedStyle::new().scrollbars(Scrollbars::Never),
        TypedStyle::new().scrollbar_none()
    );

    // Apply `overflow-x-auto + scrollbar_none` materialises `Scroll` with `Scrollbars::Never`.
    {
        let mut tx = store.tx();
        s_none.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let sc = store.row::<Scroll>(node);
    assert_eq!(sc.axes(), ScrollAxes::Horizontal);
    assert_eq!(sc.scrollbars(), Scrollbars::Never);

    // Merging preserves `scrollbars` when rhs omits it and overrides when rhs sets it.
    let preserved = s_none.clone().merged(&TypedStyle::new().opacity(0.8));
    assert_eq!(preserved.scrollbars_value(), Some(Scrollbars::Never));
    let overridden = s_none.clone().merged(&TypedStyle::new().scrollbar_always());
    assert_eq!(overridden.scrollbars_value(), Some(Scrollbars::Always));

    // Dropping `scrollbars` from the next style resets `Scroll::scrollbars` back to `Scrollbars::Auto`.
    let without_sb = TypedStyle::new().overflow_x(Overflow::Auto);
    {
        let mut tx = store.tx();
        s_none.clear_diff_from(Some(&without_sb), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Scroll>(node).scrollbars(), Scrollbars::Auto);

    // Re-apply `Always`, then full clear resets back to `Auto`.
    {
        let mut tx = store.tx();
        s_always.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Scroll>(node).scrollbars(), Scrollbars::Always);
    {
        let mut tx = store.tx();
        s_always.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Scroll>(node).scrollbars(), Scrollbars::Auto);

    // `StyleOverrideMask::mark_scrollbars()` protects standalone `Scroll::scrollbars` on apply & clear.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(node).scrollbars(Scrollbars::Always);
        tx.commit_into(&mut changes);
    }
    let mut ov = StyleOverrideMask::new();
    ov.mark_scrollbars();
    assert!(ov.has_extra(OVERRIDE_SCROLLBARS));
    {
        let mut tx = store.tx();
        s_none.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        s_none.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Scroll>(node).scrollbars(), Scrollbars::Always);

    // Conditional state-rule patches carry `scrollbars` too (`hover:scrollbar-*`).
    let hover = TypedStyle::new()
        .on_hover_with(|p| p.scrollbar_none())
        .on_active_with(|p| p.scrollbar_always())
        .on_focus_with(|p| p.scrollbar_auto());
    assert!(hover != TypedStyle::new());
}
