use super::*;

#[test]
fn arc_make_mut_shares_on_clone_and_mutates_in_place_when_unique() {
    let empty = Style::new();
    assert!(empty.state_rules_arc().is_none());
    assert!(empty.responsive_rules_arc().is_none());
    assert!(empty.container_rules_arc().is_none());

    // Chaining while unique keeps the same Arc allocation via `Arc::make_mut`.
    let chained = TypedStyle::new()
        .on_hover_with(|p| p.bg(ColorRgba::rgb(10, 20, 30)))
        .at_with(MediaQuery::compact(), |p| p.padding(8.0))
        .at_container_with(ContainerQuery::min_width(320), |p| p.gap(12.0));
    let state_ptr = Arc::as_ptr(chained.state_rules_arc().expect("state rules allocated"));
    let resp_ptr = Arc::as_ptr(
        chained
            .responsive_rules_arc()
            .expect("responsive rules allocated"),
    );
    let cont_ptr = Arc::as_ptr(
        chained
            .container_rules_arc()
            .expect("container rules allocated"),
    );

    let chained = chained
        .on_active_with(|p| p.opacity(0.8))
        .at_with(MediaQuery::expanded(), |p| p.padding(16.0))
        .at_container_with(ContainerQuery::min_width(640), |p| p.gap(20.0));
    assert_eq!(
        Arc::as_ptr(chained.state_rules_arc().expect("state")),
        state_ptr,
        "unique chaining must reuse the same Arc<Vec> allocation"
    );
    assert_eq!(
        Arc::as_ptr(chained.responsive_rules_arc().expect("resp")),
        resp_ptr
    );
    assert_eq!(
        Arc::as_ptr(chained.container_rules_arc().expect("cont")),
        cont_ptr
    );

    // Cloning shares the exact same Arc pointers (0 allocs).
    let cloned = chained.clone();
    assert!(Arc::ptr_eq(
        chained.state_rules_arc().expect("a"),
        cloned.state_rules_arc().expect("b"),
    ));
    assert!(Arc::ptr_eq(
        chained.responsive_rules_arc().expect("a"),
        cloned.responsive_rules_arc().expect("b"),
    ));
    assert!(Arc::ptr_eq(
        chained.container_rules_arc().expect("a"),
        cloned.container_rules_arc().expect("b"),
    ));

    // Mutating the clone copies-on-write without affecting the original.
    let forked = cloned.on_focus_with(|p| p.border_width(2.0));
    assert_eq!(chained.state_rules().len(), 2);
    assert_eq!(forked.state_rules().len(), 3);
    assert!(!Arc::ptr_eq(
        chained.state_rules_arc().expect("orig"),
        forked.state_rules_arc().expect("forked"),
    ));

    // Merging into an empty style shares the Arc without cloning the Vec.
    let merged = TypedStyle::new().width_px(100.0).merged(&chained);
    assert!(Arc::ptr_eq(
        chained.state_rules_arc().expect("orig"),
        merged.state_rules_arc().expect("merged"),
    ));
}

#[test]
fn style_override_mask_protects_standalone_modifiers_on_apply_and_clear() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        // Standalone fast-lane modifiers write their owned fields first.
        tx.edit::<Layout>(n)
            .width(Length::points(320.0))
            .display(Display::None);
        tx.edit::<Visual>(n)
            .opacity(0.4)
            .background(Rgba::rgb(1, 2, 3))
            .border_color(Rgba::rgb(4, 5, 6));
        tx.edit::<Typography>(n).color(Rgba::rgb(7, 8, 9));
        tx.edit::<Transform>(n).translate_x(42.0).scale_x(2.0);
        let standalone_q = MediaQuery::compact();
        let (sw, senv) = pack_media_query(standalone_q);
        tx.edit::<Responsive>(n)
            .show_on_widths(sw)
            .show_on_env(senv);
        tx.commit_into(&mut changes);
        n
    };

    let mut overrides = StyleOverrideMask::new();
    overrides
        .mark_layout(L_WIDTH)
        .mark_layout_ext(E_DISPLAY)
        .mark_style(S_OPACITY)
        .mark_bg()
        .mark_color()
        .mark_border_color()
        .mark_transform()
        .mark_show_on();

    let s1 = TypedStyle::new()
        .width_px(100.0)
        .height_px(50.0)
        .display(Display::Grid)
        .bg(ColorRgba::rgb(200, 0, 0))
        .border(2.0, ColorRgba::rgb(0, 200, 0))
        .opacity(0.95)
        .color(ColorRgba::rgb(0, 0, 200))
        .font_size(18.0)
        .transform(Transform2D::IDENTITY.with_translate(99.0, 99.0))
        .show_on(MediaQuery::expanded())
        .on_hover_with(|p| p.radius(6.0));

    {
        let mut tx = store.tx();
        s1.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    // Overridden fields remain strictly at standalone modifier values, while non-overridden fields apply.
    let lay = store.try_row::<Layout>(node).expect("Layout attached");
    assert_eq!(lay.width(), Length::points(320.0), "width must stay overridden");
    assert_eq!(lay.height(), Length::points(50.0), "non-overridden height must apply");
    assert_eq!(lay.display(), Display::None, "display must stay overridden");

    let vis = store.try_row::<Visual>(node).expect("Visual attached");
    assert!((vis.opacity() - 0.4).abs() < 1e-6, "opacity must stay overridden");
    assert_eq!(vis.background(), Rgba::rgb(1, 2, 3), "bg must stay overridden");
    assert_eq!(vis.border_color(), Rgba::rgb(4, 5, 6), "border_color must stay overridden");
    assert!((vis.border_width() - 2.0).abs() < 1e-6, "non-overridden border_width must apply");

    let typo = store.try_row::<Typography>(node).expect("Typography attached");
    assert_eq!(typo.color(), Rgba::rgb(7, 8, 9), "text color must stay overridden");
    assert!((typo.font_size() - 18.0).abs() < 1e-6, "non-overridden font_size must apply");

    let tf = store.try_row::<Transform>(node).expect("Transform attached");
    assert!((tf.translate_x() - 42.0).abs() < 1e-6, "Transform must stay overridden");
    assert!((tf.scale_x() - 2.0).abs() < 1e-6);

    let (expected_w, expected_env) = pack_media_query(MediaQuery::compact());
    let resp = store.try_row::<Responsive>(node).expect("Responsive attached");
    assert_eq!(resp.show_on_widths(), expected_w, "show_on must stay overridden");
    assert_eq!(resp.show_on_env(), expected_env);
    assert!(store.try_row::<Interaction>(node).is_some());

    // Clearing the entire TypedStyle (`next = None`) must clear non-overridden fields without
    // detaching tables or clobbering any standalone override!
    {
        let mut tx = store.tx();
        s1.clear_diff_from(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    let lay = store.try_row::<Layout>(node).expect("Layout must remain attached");
    assert_eq!(lay.width(), Length::points(320.0));
    assert_eq!(lay.display(), Display::None);
    assert_eq!(lay.height(), Length::AUTO, "non-overridden height must be cleared");

    let vis = store.try_row::<Visual>(node).expect("Visual must remain attached");
    assert!((vis.opacity() - 0.4).abs() < 1e-6);
    assert_eq!(vis.background(), Rgba::rgb(1, 2, 3));
    assert_eq!(vis.border_color(), Rgba::rgb(4, 5, 6));
    assert!((vis.border_width() - 0.0).abs() < 1e-6, "non-overridden border_width must be cleared");

    let typo = store
        .try_row::<Typography>(node)
        .expect("Typography must remain attached");
    assert_eq!(typo.color(), Rgba::rgb(7, 8, 9));
    assert!(!typo.is_font_size_explicit(), "non-overridden font_size must be cleared");

    let tf = store
        .try_row::<Transform>(node)
        .expect("Transform must remain attached");
    assert!((tf.translate_x() - 42.0).abs() < 1e-6);

    let resp = store
        .try_row::<Responsive>(node)
        .expect("Responsive must remain attached");
    assert_eq!(resp.show_on_widths(), expected_w);
    assert_eq!(resp.show_on_env(), expected_env);
}

#[test]
fn style_extension_apply_and_clear_respect_override_color_channels() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let log = Arc::new(Mutex::new(MockExtLog::default()));

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(10, 20, 30));
        tx.commit_into(&mut changes);
        n
    };

    let mut s = TypedStyle::new();
    {
        let ext = s.extension_mut::<MockColorExtension>();
        ext.bg_tag = 250;
        ext.text_tag = 180;
        ext.border_tag = 90;
        ext.log = Arc::clone(&log);
    }

    // Override ONLY bg channel (e.g. standalone `.bg_adaptive(...)`).
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_color_channels(STYLE_COLOR_BG);

    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    assert_eq!(log.lock().expect("log").applied, vec![STYLE_COLOR_BG]);
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert_eq!(
        vis.background(),
        Rgba::rgb(10, 20, 30),
        "bg override channel must protect standalone background"
    );
    assert_eq!(
        vis.border_color(),
        Rgba::rgb(0, 0, 90),
        "non-overridden border channel must be applied by extension"
    );
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert_eq!(
        typo.color(),
        Rgba::rgb(0, 180, 0),
        "non-overridden text channel must be applied by extension"
    );

    // Clear with the same override mask: extension clears text & border but preserves bg.
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    assert_eq!(log.lock().expect("log").cleared, vec![STYLE_COLOR_BG]);
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert_eq!(vis.background(), Rgba::rgb(10, 20, 30));
    assert_eq!(vis.border_color(), Rgba::TRANSPARENT);
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert!(!typo.is_color_explicit());
}

#[test]
fn typed_style_clamps_extreme_scalars_and_handles_clean_detach_without_overrides() {
    register_core_tables();
    let clamped = TypedStyle::new()
        .width(Dimension::Points(1e8))
        .height(Dimension::Percent(f32::INFINITY))
        .gap(2e7)
        .margin(-2e7)
        .font_size(1e8);
    assert_eq!(clamped.layout().width, Dimension::Points(MAX_STYLE_SCALAR));
    assert_eq!(clamped.layout().height, Dimension::Percent(0.0));
    assert_eq!(clamped.layout().gap, MAX_STYLE_SCALAR);
    assert_eq!(clamped.layout().margin.top, -MAX_STYLE_SCALAR);
    assert_eq!(clamped.style().font_size, MAX_STYLE_SCALAR);

    // Without overrides, clearing `next = None` detaches Layout, Visual, Typography, Transform cleanly.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let s = TypedStyle::new()
        .width_px(80.0)
        .bg(ColorRgba::WHITE)
        .color(ColorRgba::BLACK)
        .rotate(15.0);
    {
        let mut tx = store.tx();
        s.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    assert!(store.has::<Layout>(node));
    assert!(store.has::<Visual>(node));
    assert!(store.has::<Typography>(node));
    assert!(store.has::<Transform>(node));
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(!store.has::<Layout>(node));
    assert!(!store.has::<Visual>(node));
    assert!(!store.has::<Typography>(node));
    assert!(!store.has::<Transform>(node));
}

#[test]
fn symmetric_cross_field_override_aliasing_protects_padding_margin_gap_and_background_fill() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Case 1: Inline overrides protect physical L_PAD_LEFT/RIGHT, L_MAR_LEFT/RIGHT;
    // L_GAP override protects E_COL_GAP/E_ROW_GAP; S_BG override gates background_fill.
    let node1 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .padding_left(Length::points(11.0))
            .padding_right(Length::points(12.0))
            .margin_left(Length::points(13.0))
            .margin_right(Length::points(14.0))
            .column_gap(Length::points(15.0))
            .row_gap(Length::points(16.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(9, 8, 7));
        tx.commit_into(&mut changes);
        n
    };
    let mut ov1 = StyleOverrideMask::new();
    ov1.mark_layout_ext(
        E_PAD_INLINE_START | E_PAD_INLINE_END | E_MAR_INLINE_START | E_MAR_INLINE_END,
    )
    .mark_layout(L_GAP)
    .mark_bg();

    let s1 = TypedStyle::new()
        .padding(99.0)
        .margin(88.0)
        .column_gap(77.0)
        .row_gap(66.0)
        .linear_gradient(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        );
    {
        let mut tx = store.tx();
        s1.apply_to_tx_with_prev(None, &mut tx, node1, Some(&ov1));
        tx.commit_into(&mut changes);
    }
    let lay1 = store.try_row::<Layout>(node1).expect("Layout");
    assert_eq!(lay1.padding_left(), Length::points(11.0));
    assert_eq!(lay1.padding_right(), Length::points(12.0));
    assert_eq!(lay1.padding_top(), Length::points(99.0));
    assert_eq!(lay1.margin_left(), Length::points(13.0));
    assert_eq!(lay1.margin_right(), Length::points(14.0));
    assert_eq!(lay1.margin_top(), Length::points(88.0));
    assert_eq!(lay1.column_gap(), Length::points(15.0));
    assert_eq!(lay1.row_gap(), Length::points(16.0));
    let vis1 = store.try_row::<Visual>(node1).expect("Visual");
    assert_eq!(vis1.background(), Rgba::rgb(9, 8, 7));
    assert!(
        vis1.background_fill().is_none(),
        "S_BG override must gate background_fill"
    );

    // Case 2: Physical L_PAD_LEFT/RIGHT & L_MAR_LEFT/RIGHT overrides prevent setting
    // padding_inline_logical / margin_inline_logical when no inline edge is written.
    let node2 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[node1, n]);
        tx.edit::<Layout>(n)
            .padding_left(Length::points(5.0))
            .padding_right(Length::points(6.0))
            .margin_left(Length::points(7.0))
            .margin_right(Length::points(8.0));
        tx.commit_into(&mut changes);
        n
    };
    let mut ov2 = StyleOverrideMask::new();
    ov2.mark_layout(L_PAD_LEFT | L_PAD_RIGHT | L_MAR_LEFT | L_MAR_RIGHT);
    let s2 = TypedStyle::new()
        .padding_inline_start(50.0)
        .padding_inline_end(60.0)
        .margin_inline_start(70.0)
        .margin_inline_end(80.0);
    {
        let mut tx = store.tx();
        s2.apply_to_tx_with_prev(None, &mut tx, node2, Some(&ov2));
        tx.commit_into(&mut changes);
    }
    let lay2 = store.try_row::<Layout>(node2).expect("Layout");
    assert!(!lay2.padding_inline_logical(), "must not set logical flag when all inline padding edges are overridden");
    assert!(!lay2.margin_inline_logical(), "must not set logical flag when all inline margin edges are overridden");
    assert_eq!(lay2.padding_left(), Length::points(5.0));
    assert_eq!(lay2.padding_right(), Length::points(6.0));
    assert_eq!(lay2.margin_left(), Length::points(7.0));
    assert_eq!(lay2.margin_right(), Length::points(8.0));
}

