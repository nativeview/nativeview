use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, MenuAction, MenuItemState, MenuRowKind, MenuSubmenu,
    decode_context_menu_event,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::ContextMenuSkiaSystem;

#[test]
fn skia_popup_keyboard_pointer_submenu_and_deferred_resolution() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin")
            .state(MenuItemState::On)
            .keeps_menu_presented()
            .into(),
        MenuSubmenu::new(
            10,
            "More",
            vec![MenuAction::new(11, "Archive").into()],
        )
        .into(),
        ContextMenuItem::Separator,
        ContextMenuItem::Deferred { deferred_id: 42 },
        MenuAction::new(99, "Delete").destructive().into(),
    ])
    .title("Actions");
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "Menu".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut events = EventBatchBuf::new();
    assert!(sys.open(
        &store, node, 20.0, 20.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(10), &mut events,
    ));
    assert!(sys.is_open());

    let v = events.as_validated();
    assert_eq!(v.len(), 3);
    assert_eq!(decode_context_menu_event(&v.get(0).expect("e0")), Some(ContextMenuEventData::WillOpen));
    assert_eq!(
        decode_context_menu_event(&v.get(1).expect("e1")),
        Some(ContextMenuEventData::DeferredRequest { deferred_id: 42 })
    );
    assert_eq!(decode_context_menu_event(&v.get(2).expect("e2")), Some(ContextMenuEventData::DidOpen));

    {
        let mut tx = store.tx();
        let def = ContextMenuDeferred::single(1, 42, vec![MenuAction::new(43, "Translate").into()]);
        tx.set_resource(node, ContextMenu::DEFERRED_RESOLUTION, Some(&def));
        tx.commit_into(&mut ChangeSet::default());
    }
    nativeview_backend_skia::CompositorTableSystem::prepare_batch(&sys, &store, &[node], &[]);
    let popup = sys.active_popup().expect("popup still open");
    assert!(popup.rows.iter().any(|r| matches!(r.kind, MenuRowKind::Action { id: 43, .. })));

    let mut ev2 = EventBatchBuf::new();
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(20), &mut ev2));
    assert!(sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev2.as_validated().get(0).expect("act")),
        Some(ContextMenuEventData::Action { item_id: 1 })
    );

    let mut ev3 = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(30), &mut ev3));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(31), &mut ev3));
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(32), &mut ev3));
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(33), &mut ev3));
    assert!(!sys.is_open());
    let v3 = ev3.as_validated();
    assert_eq!(decode_context_menu_event(&v3.get(0).expect("a")), Some(ContextMenuEventData::Action { item_id: 11 }));
    assert_eq!(decode_context_menu_event(&v3.get(1).expect("wc")), Some(ContextMenuEventData::WillClose));
    assert_eq!(decode_context_menu_event(&v3.get(2).expect("dc")), Some(ContextMenuEventData::DidClose));
}

#[test]
fn skia_cascading_submenu_hover_corridor_holds_diagonal_flips_and_clicks() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            10,
            "Export",
            vec![
                MenuAction::new(11, "PNG").into(),
                MenuAction::new(12, "JPEG").into(),
                MenuAction::new(13, "SVG").into(),
                MenuAction::new(14, "PDF").into(),
            ],
        )
        .into(),
        MenuSubmenu::new(20, "Share", vec![MenuAction::new(21, "Copy Link").into()]).into(),
        MenuAction::new(30, "Rename").into(),
    ]);
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "File".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut events = EventBatchBuf::new();
    assert!(sys.open(
        &store, node, 40.0, 100.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(10), &mut events,
    ));

    let popup = sys.active_popup().expect("open");
    let export_row_y = popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5;
    let share_row_y = popup.origin_y + popup.rows[1].y + popup.rows[1].height * 0.5;
    let mid_x = popup.origin_x + popup.width * 0.6;
    let right_x = popup.origin_x + popup.width - 8.0;

    assert!(sys.handle_pointer_move(mid_x, export_row_y));
    let popup = sys.active_popup().expect("open");
    let cascade = popup.cascade.as_ref().expect("Export cascade panel should open on hover");
    assert_eq!(cascade.submenu_id, 10);
    assert!(cascade.origin_x >= popup.origin_x + popup.width - 4.0);
    let pdf_x = cascade.origin_x + 20.0;
    let pdf_y = cascade.origin_y + cascade.rows[3].y + cascade.rows[3].height * 0.5;

    let t0 = 5_000_000;
    assert!(!sys.handle_pointer_move_at(right_x, share_row_y, t0));
    assert_eq!(sys.active_popup().expect("open").cascade.as_ref().map(|c| c.submenu_id), Some(10));
    assert_eq!(sys.dwell_remaining_ms(t0), Some(140));
    assert!(!sys.tick_at(t0 + 100_000));
    assert_eq!(sys.active_popup().expect("open").cascade.as_ref().map(|c| c.submenu_id), Some(10));
    assert!(sys.tick_at(t0 + 140_000));
    assert_eq!(sys.active_popup().expect("open").cascade.as_ref().map(|c| c.submenu_id), Some(20));
    assert_eq!(sys.dwell_remaining_ms(t0 + 140_000), None);

    let t1 = 6_000_000;
    assert!(sys.handle_pointer_move_at(mid_x, export_row_y, t1));
    assert!(!sys.handle_pointer_move_at(right_x, share_row_y, t1 + 16_000));
    assert_eq!(sys.dwell_remaining_ms(t1 + 16_000), Some(140));
    let _ = sys.handle_pointer_move_at(pdf_x, pdf_y, t1 + 40_000);
    assert_eq!(sys.dwell_remaining_ms(t1 + 40_000), None);
    assert!(!sys.tick_at(t1 + 200_000));
    assert_eq!(sys.active_popup().expect("open").cascade.as_ref().map(|c| c.submenu_id), Some(10));

    let t2 = 7_000_000;
    let _ = sys.handle_pointer_move_at(mid_x, export_row_y, t2);
    let _ = sys.handle_pointer_move_at(popup.origin_x + 12.0, share_row_y, t2 + 16_000);
    assert_eq!(sys.active_popup().expect("open").cascade.as_ref().map(|c| c.submenu_id), Some(20));

    let _ = sys.handle_pointer_move(mid_x, export_row_y);
    let _ = sys.handle_pointer_move(pdf_x, pdf_y);
    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(pdf_x, pdf_y, SurfaceId::ROOT, TimestampUs(50), &mut ev_click));
    assert!(!sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev_click.as_validated().get(0).expect("pdf")),
        Some(ContextMenuEventData::Action { item_id: 14 })
    );
}

#[test]
fn touch_menu_scales_typography_icons_padding_and_panel_geometry_coherently() {
    use crate::layout::PanelMetrics;

    let desktop = PanelMetrics { touch: false, is_rtl: false };
    let touch = PanelMetrics { touch: true, is_rtl: false };
    assert_eq!((desktop.label_font_size(), touch.label_font_size()), (13.0, 16.0));
    assert_eq!((desktop.small_font_size(), touch.small_font_size()), (12.0, 13.0));
    assert_eq!((desktop.leading_cell(), touch.leading_cell()), (16.0, 20.0));
    assert_eq!((desktop.leading_gap(), touch.leading_gap()), (8.0, 12.0));
    assert!(touch.padding_x() > desktop.padding_x());
    assert!(touch.padding_y() > desktop.padding_y());
    assert_eq!(touch.item_radius(), touch.corner_radius() - touch.padding_y(), "concentric touch radius");
    assert!(touch.header_height() > desktop.header_height());
    assert!(touch.subtitle_extra_height() > desktop.subtitle_extra_height());
    assert!(touch.separator_height() > desktop.separator_height());
    assert!(touch.compact_medium_cell_height() > desktop.compact_medium_cell_height());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger]);
    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Share Link").icon("link").subtitle("Copy URL to clipboard").into(),
        ContextMenuItem::Separator,
        MenuAction::new(2, "Delete").icon("trash").destructive().into(),
    ])
    .title("Actions");
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let open = |touch_in: bool| {
        let sys = ContextMenuSkiaSystem::new();
        let mut ev = EventBatchBuf::new();
        assert!(sys.open_for_ancestor(&store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, touch_in));
        sys.active_popup().expect("popup")
    };
    let p_desk = open(false);
    let p_touch = open(true);
    assert!(p_touch.width > p_desk.width, "touch 16px labels & padding widen menu: {} vs {}", p_touch.width, p_desk.width);
    assert!(p_touch.height > p_desk.height, "touch 44px rows & headers heighten menu: {} vs {}", p_touch.height, p_desk.height);
    assert_eq!(p_touch.rows[0].height, touch.header_height());
    assert_eq!(p_touch.rows[1].height, touch.item_height() + touch.subtitle_extra_height());
    assert_eq!(p_touch.rows[2].height, touch.separator_height());
    assert_eq!(p_touch.rows[3].height, touch.item_height());
}

#[test]
fn a_menu_opened_by_a_finger_has_touch_sized_rows_and_no_highlight() {
    use nativeview_context_menu::policy::{menu_item_height, menu_touch_item_height};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger]);
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Reply").into(), MenuAction::new(2, "Copy").into()]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    for (touch, height, active) in [(false, menu_item_height(), Some(0)), (true, menu_touch_item_height(), None)] {
        let sys = ContextMenuSkiaSystem::new();
        let mut ev = EventBatchBuf::new();
        assert!(sys.open_for_ancestor(&store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, touch));
        let popup = sys.active_popup().expect("popup");
        assert!(popup.rows.iter().all(|r| r.height == height), "touch: {touch}");
        assert_eq!(popup.active_row, active, "touch: {touch}");
    }
}

#[test]
fn compact_cells_run_from_the_reading_side_for_painting_and_hit_testing() {
    use crate::layout::{hit_row, layout_rows, PanelMetrics};
    use nativeview_context_menu::{
        flatten_menu_level_sized, MenuActionAttributes, MenuElementSize, MenuIconRenderingMode,
        MenuItemState, MenuNode,
    };

    let nodes = [1, 2, 3].map(|id| MenuNode::Action {
        id,
        title: id.to_string(),
        subtitle: None,
        icon: None,
        icon_color: None,
        icon_rendering: MenuIconRenderingMode::Automatic,
        attributes: MenuActionAttributes::NONE,
        state: MenuItemState::Off,
    });
    let cells = |is_rtl| {
        let mut kinds = Vec::new();
        flatten_menu_level_sized(&nodes, MenuElementSize::Small, &mut kinds);
        layout_rows(kinds, 800.0, PanelMetrics { touch: false, is_rtl })
    };
    let (ltr, rtl) = (cells(false), cells(true));
    for (i, (l, r)) in ltr.rows.iter().zip(&rtl.rows).enumerate() {
        assert!((l.x + r.x + r.width - ltr.width).abs() < 0.01, "cell {i} is mirrored");
        assert_eq!(hit_row(&rtl.rows, nativeview_layout::overlay::Rect::new(0.0, 0.0, rtl.width, 200.0), r.x + 2.0, r.y + 2.0), Some(i));
    }
    assert!(rtl.rows[0].x > rtl.rows[2].x);
}

#[test]
fn panel_width_clamps_to_narrow_viewport_and_real_text_measurement_grows_for_long_subtitle() {
    use crate::layout::{layout_rows, PanelMetrics};
    use nativeview_context_menu::policy::menu_viewport_margin;

    let metrics = PanelMetrics { touch: true, is_rtl: false };
    let short_rows = vec![MenuRowKind::Action {
        id: 1,
        title: "Pin".into(),
        subtitle: Some("Short".into()),
        icon: None,
        icon_color: None,
        icon_rendering: nativeview_context_menu::MenuIconRenderingMode::Automatic,
        attributes: nativeview_context_menu::MenuActionAttributes::NONE,
        state: MenuItemState::Off,
        element_size: nativeview_context_menu::MenuElementSize::Large,
    }];
    let long_rows = vec![MenuRowKind::Action {
        id: 1,
        title: "Pin".into(),
        subtitle: Some("A much longer descriptive subtitle that should widen the panel".into()),
        icon: None,
        icon_color: None,
        icon_rendering: nativeview_context_menu::MenuIconRenderingMode::Automatic,
        attributes: nativeview_context_menu::MenuActionAttributes::NONE,
        state: MenuItemState::Off,
        element_size: nativeview_context_menu::MenuElementSize::Large,
    }];

    let wide_short = layout_rows(short_rows, 800.0, metrics);
    let wide_long = layout_rows(long_rows.clone(), 800.0, metrics);
    assert!(wide_long.width > wide_short.width, "real subtitle measurement widens panel");

    let narrow_vw = 240.0;
    let narrow = layout_rows(long_rows, narrow_vw, metrics);
    assert!(
        narrow.width <= narrow_vw - 2.0 * menu_viewport_margin() + 0.01,
        "panel must clamp to narrow viewport: {} <= {}",
        narrow.width,
        narrow_vw - 2.0 * menu_viewport_margin()
    );
}
