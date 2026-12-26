use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferred, ContextMenuEventData, ContextMenuItem, ContextMenuSpec,
    ContextMenuValue, MenuAction, MenuItemState, MenuSubmenu, decode_context_menu_event,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::ContextMenuSkiaSystem;
use nativeview_context_menu::MenuRowKind;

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
        &store,
        node,
        20.0,
        20.0,
        800.0,
        600.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut events,
    ));
    assert!(sys.is_open());

    // WillOpen + DeferredRequest(42) + DidOpen emitted.
    let v = events.as_validated();
    assert_eq!(v.len(), 3);
    assert_eq!(decode_context_menu_event(&v.get(0).expect("e0")), Some(ContextMenuEventData::WillOpen));
    assert_eq!(
        decode_context_menu_event(&v.get(1).expect("e1")),
        Some(ContextMenuEventData::DeferredRequest { deferred_id: 42 })
    );
    assert_eq!(decode_context_menu_event(&v.get(2).expect("e2")), Some(ContextMenuEventData::DidOpen));

    // Resolve deferred 42 live in store and notify prepare_batch.
    {
        let mut tx = store.tx();
        let def = ContextMenuDeferred::single(
            1,
            42,
            vec![MenuAction::new(43, "Translate").into()],
        );
        tx.set_resource(node, ContextMenu::DEFERRED_RESOLUTION, Some(&def));
        tx.commit_into(&mut ChangeSet::default());
    }
    nativeview_backend_skia::SkiaTableSystem::prepare_batch(&sys, &store, &[node], &[]);
    let popup = sys.active_popup().expect("popup still open");
    assert!(popup.rows.iter().any(|r| matches!(r.kind, MenuRowKind::Action { id: 43, .. })));

    // Enter on "Pin" emits Action(1) and keeps menu presented.
    let mut ev2 = EventBatchBuf::new();
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(20), &mut ev2));
    assert!(sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev2.as_validated().get(0).expect("act")),
        Some(ContextMenuEventData::Action { item_id: 1 })
    );

    // ArrowDown -> submenu "More", ArrowRight enters submenu, Enter activates "Archive" and closes.
    let mut ev3 = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(30), &mut ev3));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(31), &mut ev3));
    // First interactive row in submenu is Back, ArrowDown moves to "Archive".
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(32), &mut ev3));
    assert!(sys.handle_key("Enter", SurfaceId::ROOT, TimestampUs(33), &mut ev3));
    assert!(!sys.is_open());
    let v3 = ev3.as_validated();
    assert_eq!(
        decode_context_menu_event(&v3.get(0).expect("a")),
        Some(ContextMenuEventData::Action { item_id: 11 })
    );
    assert_eq!(
        decode_context_menu_event(&v3.get(1).expect("wc")),
        Some(ContextMenuEventData::WillClose)
    );
    assert_eq!(
        decode_context_menu_event(&v3.get(2).expect("dc")),
        Some(ContextMenuEventData::DidClose)
    );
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
        MenuSubmenu::new(
            20,
            "Share",
            vec![MenuAction::new(21, "Copy Link").into()],
        )
        .into(),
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
        &store,
        node,
        40.0,
        100.0,
        800.0,
        600.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut events,
    ));

    let popup = sys.active_popup().expect("open");
    let export_row_y = popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5;
    let share_row_y = popup.origin_y + popup.rows[1].y + popup.rows[1].height * 0.5;
    let mid_x = popup.origin_x + popup.width * 0.6;
    let right_x = popup.origin_x + popup.width - 8.0;

    // Hover Export -> opens side-by-side cascade submenu to the right.
    assert!(sys.handle_pointer_move(mid_x, export_row_y));
    let popup = sys.active_popup().expect("open");
    let cascade = popup.cascade.as_ref().expect("Export cascade panel should open on hover");
    assert_eq!(cascade.submenu_id, 10);
    assert!(cascade.origin_x >= popup.origin_x + popup.width - 4.0);
    let pdf_x = cascade.origin_x + 20.0;
    let pdf_y = cascade.origin_y + cascade.rows[3].y + cascade.rows[3].height * 0.5;

    // Move diagonally across Share toward PDF inside Export's safe polygon -> Export stays open
    // and arms the 140ms dwell timer.
    let t0 = 5_000_000;
    assert!(!sys.handle_pointer_move_at(right_x, share_row_y, t0));
    let popup = sys.active_popup().expect("open");
    assert_eq!(
        popup.cascade.as_ref().map(|c| c.submenu_id),
        Some(10),
        "Export cascade must stay open during diagonal move across Share"
    );
    assert_eq!(sys.dwell_remaining_ms(t0), Some(140));
    // Still held before 140ms elapses.
    assert!(!sys.tick_at(t0 + 100_000));
    assert_eq!(sys.active_popup().unwrap().cascade.as_ref().map(|c| c.submenu_id), Some(10));
    // Pausing on Share for 140ms commits the switch to Share!
    assert!(sys.tick_at(t0 + 140_000));
    assert_eq!(
        sys.active_popup().unwrap().cascade.as_ref().map(|c| c.submenu_id),
        Some(20),
        "Dwelling 140ms on Share inside the corridor must commit to Share"
    );
    assert_eq!(sys.dwell_remaining_ms(t0 + 140_000), None);

    // Re-open Export, move diagonally across Share, then enter Export's panel -> cancels dwell.
    let t1 = 6_000_000;
    assert!(sys.handle_pointer_move_at(mid_x, export_row_y, t1));
    assert!(!sys.handle_pointer_move_at(right_x, share_row_y, t1 + 16_000));
    assert_eq!(sys.dwell_remaining_ms(t1 + 16_000), Some(140));
    let _ = sys.handle_pointer_move_at(pdf_x, pdf_y, t1 + 40_000);
    assert_eq!(sys.dwell_remaining_ms(t1 + 40_000), None);
    assert!(!sys.tick_at(t1 + 200_000));
    assert_eq!(sys.active_popup().unwrap().cascade.as_ref().map(|c| c.submenu_id), Some(10));

    // Move straight down on the left side of Share (outside safe polygon) -> switches immediately!
    let t2 = 7_000_000;
    let _ = sys.handle_pointer_move_at(mid_x, export_row_y, t2);
    let _ = sys.handle_pointer_move_at(popup.origin_x + 12.0, share_row_y, t2 + 16_000);
    let popup = sys.active_popup().expect("open");
    assert_eq!(
        popup.cascade.as_ref().map(|c| c.submenu_id),
        Some(20),
        "Moving outside safe polygon must switch immediately to Share"
    );

    // Re-open Export and click PDF inside the cascading submenu -> activates Action(14) & closes.
    let _ = sys.handle_pointer_move(mid_x, export_row_y);
    let _ = sys.handle_pointer_move(pdf_x, pdf_y);
    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        pdf_x,
        pdf_y,
        SurfaceId::ROOT,
        TimestampUs(50),
        &mut ev_click,
    ));
    assert!(!sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev_click.as_validated().get(0).expect("pdf")),
        Some(ContextMenuEventData::Action { item_id: 14 })
    );
}

#[test]
fn skia_preview_accessories_clamping_hit_routing_painting_and_dismiss_revision() {
    use nativeview_abi::InteractionEvent;
    use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
    use nativeview_context_menu::policy::menu_viewport_margin;
    use nativeview_context_menu::{
        AccessoryAlignment, AccessoryEdge, AccessoryLocation, MenuAccessory, PreviewConfig,
        StackRect,
    };
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, TextContent, Visual};

    use crate::ContextMenuHit;

    fn overlaps(a: StackRect, b: StackRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    let preview_node = tx.create();
    let preview_title = tx.create();
    let acc_bar = tx.create();
    let react_like = tx.create();
    let react_fire = tx.create();
    let badge_non_interactive = tx.create();

    tx.set_children(NodeId::ROOT, &[trigger, preview_node, acc_bar, badge_non_interactive]);
    tx.set_children(preview_node, &[preview_title]);
    tx.set_children(acc_bar, &[react_like, react_fire]);

    tx.edit::<TextContent>(preview_title).text("Design Asset Preview");
    tx.edit::<Layout>(acc_bar)
        .flex_direction(FlexDirection::Row)
        .width(Length::points(140.0))
        .height(Length::points(36.0));
    tx.edit::<Visual>(acc_bar).border_radius(18.0);
    tx.edit::<Interaction>(react_like).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(react_like).text("👍");
    tx.edit::<Interaction>(react_fire).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(react_fire).text("🔥");
    tx.edit::<Layout>(badge_non_interactive)
        .width(Length::points(100.0))
        .height(Length::points(26.0));
    tx.edit::<TextContent>(badge_non_interactive).text("Read-only");

    let spec = ContextMenuSpec::new(vec![
        MenuAction::new(1, "Pin").keeps_menu_presented().into(),
        MenuAction::new(2, "Delete").destructive().into(),
    ])
    .title("Asset")
    .preview(PreviewConfig::custom(preview_node).size(240.0, 96.0).border_radius(12.0))
    .accessories(vec![
        MenuAccessory::new(acc_bar)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center)
            .offset(0.0, -10.0)
            .interactive(true),
        MenuAccessory::new(badge_non_interactive)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::End)
            .offset(0.0, 8.0)
            .interactive(false),
    ]);

    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: "Asset menu".to_owned(),
        dismiss_revision: 0,
    }
    .write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut events = EventBatchBuf::new();
    // Open near bottom-right corner -> entire stack must rigidly clamp inside viewport.
    assert!(sys.open(
        &store,
        trigger,
        790.0,
        590.0,
        800.0,
        600.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut events,
    ));

    let popup = sys.active_popup().expect("open popup");
    let pv = popup.preview.expect("placed preview");
    assert_eq!(pv.node_id, preview_node);
    assert_eq!((pv.width, pv.height, pv.border_radius), (240.0, 96.0, 12.0));
    assert_eq!(popup.accessories.len(), 2);
    let interactive_acc = &popup.accessories[0];
    let inert_acc = &popup.accessories[1];
    assert!(interactive_acc.interactive);
    assert!(!inert_acc.interactive);
    assert_eq!(interactive_acc.child_hits.len(), 2);

    let margin = menu_viewport_margin();
    let menu_rect = StackRect::new(popup.origin_x, popup.origin_y, popup.width, popup.height);
    let all = [menu_rect, pv.rect(), interactive_acc.rect(), inert_acc.rect()];
    for (i, a) in all.iter().enumerate() {
        assert!(
            a.x >= margin - 0.01 && a.right() <= 800.0 - margin + 0.01,
            "X out of viewport: {a:?}"
        );
        assert!(
            a.y >= margin - 0.01 && a.bottom() <= 600.0 - margin + 0.01,
            "Y out of viewport: {a:?}"
        );
        for b in &all[i + 1..] {
            assert!(!overlaps(*a, *b), "overlay rects must not overlap: {a:?} vs {b:?}");
        }
    }

    // Paint via the top-layer `ContextMenuPaintLayer` (while `SkiaTableSystem::paint` returns
    // `false` so the trigger node's own content is never overwritten or clipped).
    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("skia surface");
    let target = PluginCanvas::new(surface.canvas(), 800.0, 600.0, Rgba::BLACK);
    assert!(!SkiaTableSystem::paint(&sys, &store, trigger, &target));
    let mut layer = crate::ContextMenuPaintLayer::new();
    layer.prepare(&sys, &store, false, |_| nativeview_backend_skia::VisualSnapshot::default());
    assert!(layer.is_active());
    nativeview_backend_skia::PaintLayer::paint(&layer, surface.canvas(), 1.0);

    // Clicking the second reaction button inside the interactive accessory routes Press to
    // `react_fire` and keeps the menu open!
    let fire_hit = interactive_acc.child_hits[1];
    assert_eq!(fire_hit.node_id, react_fire);
    let fx = fire_hit.x + fire_hit.width * 0.5;
    let fy = fire_hit.y + fire_hit.height * 0.5;
    assert_eq!(
        sys.hit_test_stack(fx, fy),
        Some(ContextMenuHit::Accessory {
            accessory_node: acc_bar,
            target_node: react_fire,
        })
    );
    let mut ev_acc = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(fx, fy, SurfaceId::ROOT, TimestampUs(20), &mut ev_acc));
    assert!(sys.is_open(), "interactive accessory click keeps menu open until dismissed");
    let v_acc = ev_acc.as_validated();
    assert_eq!(v_acc.len(), 1);
    let press_ev = v_acc.get(0).expect("press event");
    assert_eq!(press_ev.node(), react_fire);
    assert_eq!(press_ev.as_event::<InteractionEvent>(Interaction::KEY), Some(InteractionEvent::Press));

    // Programmatic `dismiss_revision` bump closes the popup and emits WillClose + DidClose.
    {
        let mut tx = store.tx();
        tx.edit::<ContextMenu>(trigger).dismiss_revision(1);
        tx.commit_into(&mut ChangeSet::default());
    }
    let mut ev_dismiss = EventBatchBuf::new();
    sys.sync_from_store_with_events(&store, SurfaceId::ROOT, TimestampUs(30), &mut ev_dismiss);
    assert!(!sys.is_open(), "dismiss_revision bump must close active popup");
    let vd = ev_dismiss.as_validated();
    assert_eq!(vd.len(), 2);
    assert_eq!(decode_context_menu_event(&vd.get(0).expect("wc")), Some(ContextMenuEventData::WillClose));
    assert_eq!(decode_context_menu_event(&vd.get(1).expect("dc")), Some(ContextMenuEventData::DidClose));

    // Reopen and tap Preview -> emits PreviewCommit + WillClose + DidClose and closes.
    let mut ev_reopen = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 200.0, 220.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(40), &mut ev_reopen));
    let pv2 = sys.active_popup().expect("reopened").preview.expect("pv2");
    let mut ev_pv = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        pv2.x + pv2.width * 0.5,
        pv2.y + pv2.height * 0.5,
        SurfaceId::ROOT,
        TimestampUs(50),
        &mut ev_pv,
    ));
    assert!(!sys.is_open());
    let vpv = ev_pv.as_validated();
    assert_eq!(vpv.len(), 3);
    assert_eq!(decode_context_menu_event(&vpv.get(0).expect("pc")), Some(ContextMenuEventData::PreviewCommit));
    assert_eq!(decode_context_menu_event(&vpv.get(1).expect("wc")), Some(ContextMenuEventData::WillClose));
    assert_eq!(decode_context_menu_event(&vpv.get(2).expect("dc")), Some(ContextMenuEventData::DidClose));

    // Reopen and click non-interactive accessory -> treated as outside click (light-dismiss).
    let mut ev_reopen2 = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 200.0, 220.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(60), &mut ev_reopen2));
    let inert2 = sys.active_popup().expect("reopened2").accessories[1].clone();
    assert_eq!(sys.hit_test_stack(inert2.x + inert2.width * 0.5, inert2.y + inert2.height * 0.5), None);
    let mut ev_inert = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        inert2.x + inert2.width * 0.5,
        inert2.y + inert2.height * 0.5,
        SurfaceId::ROOT,
        TimestampUs(70),
        &mut ev_inert,
    ));
    assert!(!sys.is_open(), "non-interactive accessory click light-dismisses");
    let vi = ev_inert.as_validated();
    assert_eq!(decode_context_menu_event(&vi.get(0).expect("wc")), Some(ContextMenuEventData::WillClose));
    assert_eq!(decode_context_menu_event(&vi.get(1).expect("dc")), Some(ContextMenuEventData::DidClose));
}

#[test]
fn skia_element_size_compact_cells_hit_testing_tinted_icons_and_stretched_extras() {
    use nativeview_abi::InteractionEvent;
    use nativeview_backend_skia::PaintLayer;
    use nativeview_context_menu::policy::menu_viewport_margin;
    use nativeview_context_menu::{
        AccessoryAlignment, AccessoryEdge, AccessoryLocation, MenuAccessory, MenuElementSize,
        MenuIconRenderingMode, PreviewConfig, PreviewSize,
    };
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, TextContent};

    use crate::ContextMenuHit;

    let icon_blue = u32::from_le_bytes([0x25, 0x63, 0xEB, 0xFF]);
    let preview_bg = u32::from_le_bytes([0x18, 0x77, 0x33, 0xFF]);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    let pv_node = tx.create();
    let acc_stretch_target = tx.create();
    let acc_btn_a = tx.create();
    let acc_btn_b = tx.create();
    let acc_stretch_screen = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger, pv_node, acc_stretch_target, acc_stretch_screen]);
    tx.set_children(acc_stretch_target, &[acc_btn_a, acc_btn_b]);
    tx.edit::<TextContent>(pv_node).text("Stretched Preview");
    tx.edit::<Layout>(pv_node).width(Length::points(120.0)).height(Length::points(80.0));
    tx.edit::<Layout>(acc_stretch_target)
        .flex_direction(FlexDirection::Row)
        .width(Length::points(90.0))
        .height(Length::points(36.0));
    tx.edit::<Interaction>(acc_btn_a).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(acc_btn_a).text("A");
    tx.edit::<Interaction>(acc_btn_b).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(acc_btn_b).text("B");
    tx.edit::<Layout>(acc_stretch_screen)
        .width(Length::points(80.0))
        .height(Length::points(30.0));
    tx.edit::<TextContent>(acc_stretch_screen).text("Banner");

    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            100,
            "Quick",
            vec![
                MenuAction::new(1, "Pin")
                    .icon("pin.fill")
                    .icon_color(icon_blue)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical)
                    .keeps_menu_presented()
                    .into(),
                MenuAction::new(2, "Copy")
                    .icon("doc.on.doc")
                    .icon_color(icon_blue)
                    .into(),
                MenuAction::new(3, "Share")
                    .icon("square.and.arrow.up")
                    .icon_color(icon_blue)
                    .into(),
            ],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Small)
        .into(),
        MenuSubmenu::new(
            200,
            "Two Up",
            vec![
                MenuAction::new(21, "One").icon("list.bullet").into(),
                MenuAction::new(22, "Two").icon("link").into(),
                MenuAction::new(23, "Three").icon("clock").into(),
            ],
        )
        .display_inline()
        .preferred_element_size(MenuElementSize::Medium)
        .into(),
    ])
    .preview(
        PreviewConfig::custom(pv_node)
            .size_mode(PreviewSize::Stretch)
            .background_color(preview_bg),
    )
    .accessories(vec![
        MenuAccessory::new(acc_stretch_target)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom)
            .alignment(AccessoryAlignment::StretchTarget)
            .interactive(true),
        MenuAccessory::new(acc_stretch_screen)
            .location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::StretchScreen)
            .interactive(false),
    ]);
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 180.0, 260.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev));
    let popup = sys.active_popup().expect("popup");

    // Small strip: rows[1..=3] share the same Y and are horizontally ordered without overlap.
    let (r_pin, r_copy, r_share) = (&popup.rows[1], &popup.rows[2], &popup.rows[3]);
    assert_eq!(r_pin.y, r_copy.y);
    assert_eq!(r_copy.y, r_share.y);
    assert!(r_pin.x + r_pin.width < r_copy.x);
    assert!(r_copy.x + r_copy.width < r_share.x);

    // Hit-testing each compact cell by X resolves its exact row index!
    let hit_pin = popup.hit_test(popup.origin_x + r_pin.x + r_pin.width * 0.5, popup.origin_y + r_pin.y + 10.0);
    let hit_copy = popup.hit_test(popup.origin_x + r_copy.x + r_copy.width * 0.5, popup.origin_y + r_copy.y + 10.0);
    let hit_share = popup.hit_test(popup.origin_x + r_share.x + r_share.width * 0.5, popup.origin_y + r_share.y + 10.0);
    assert_eq!((hit_pin, hit_copy, hit_share), (Some(1), Some(2), Some(3)));

    // Medium 2-up grid: One & Two share row 0, Three sits on row 1.
    let idx_one = popup.rows.iter().position(|r| matches!(r.kind, MenuRowKind::Action { id: 21, .. })).expect("one");
    let (r_one, r_two, r_three) = (&popup.rows[idx_one], &popup.rows[idx_one + 1], &popup.rows[idx_one + 2]);
    assert_eq!(r_one.y, r_two.y);
    assert!(r_one.x + r_one.width < r_two.x);
    assert!(r_three.y >= r_one.y + r_one.height);

    // PreviewSize::Stretch + background_color propagated cleanly.
    let pv = popup.preview.expect("placed preview");
    assert_eq!(pv.width, popup.width, "PreviewSize::Stretch matches menu width");
    assert_eq!(pv.background_color, Some(Rgba(preview_bg)));

    // StretchTarget matches menu width and distributes child_hits across full stretched span.
    let st_target = &popup.accessories[0];
    assert_eq!(st_target.width, popup.width);
    assert_eq!(st_target.child_hits.len(), 2);
    let right_btn = st_target.child_hits[1];
    assert!(right_btn.x + right_btn.width > st_target.x + st_target.width - 10.0);
    assert_eq!(
        sys.hit_test_stack(right_btn.x + right_btn.width * 0.5, right_btn.y + right_btn.height * 0.5),
        Some(ContextMenuHit::Accessory {
            accessory_node: acc_stretch_target,
            target_node: acc_btn_b,
        })
    );
    // StretchScreen spans viewport minus margins.
    let st_screen = &popup.accessories[1];
    assert_eq!(st_screen.width, 800.0 - 2.0 * menu_viewport_margin());

    // Paint via ContextMenuPaintLayer and verify preview background color + tinted icon pixels!
    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
    let mut layer = crate::ContextMenuPaintLayer::new();
    layer.prepare(&sys, &store, false, |_| nativeview_backend_skia::VisualSnapshot::default());
    layer.paint(surface.canvas(), 1.0);
    let img = surface.image_snapshot();
    let mut px = [0u8; 4];
    let info = skia_safe::ImageInfo::new(
        (1, 1),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Premul,
        None,
    );
    assert!(img.read_pixels(&info, &mut px, 4, ((pv.x + pv.width - 10.0) as i32, (pv.y + pv.height - 10.0) as i32), skia_safe::image::CachingHint::Disallow));
    assert_eq!((px[0], px[1], px[2]), (0x18, 0x77, 0x33), "PreviewConfig::background_color must fill preview platter");

    // Clicking the middle compact cell ("Copy") fires Action(2) and closes!
    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        popup.origin_x + r_copy.x + r_copy.width * 0.5,
        popup.origin_y + r_copy.y + 10.0,
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut ev_click,
    ));
    assert!(!sys.is_open());
    assert_eq!(
        decode_context_menu_event(&ev_click.as_validated().get(0).expect("copy")),
        Some(ContextMenuEventData::Action { item_id: 2 })
    );
}

#[test]
fn scrub_targets_are_accessory_controls_and_enabled_rows_and_controls_paint_their_state_style() {
    use nativeview_abi::{InteractionEvent, ScrubTarget};
    use nativeview_backend_skia::{PaintLayer, VisualSnapshot};
    use nativeview_context_menu::{AccessoryAlignment, AccessoryEdge, AccessoryLocation, MenuAccessory};
    use nativeview_store::{Length, Rgba};
    use nativeview_tables::tables::{FlexDirection, Interaction, Layout, TextContent};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (trigger, acc_bar, btn_a, btn_b) = (tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, acc_bar]);
    tx.set_children(acc_bar, &[btn_a, btn_b]);
    tx.edit::<Layout>(acc_bar).flex_direction(FlexDirection::Row).width(Length::points(120.0)).height(Length::points(36.0));
    tx.edit::<Interaction>(btn_a).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(btn_a).text("👍");
    tx.edit::<Interaction>(btn_b).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(btn_b).text("❤️");
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()]).accessory(
        MenuAccessory::new(acc_bar).location(AccessoryLocation::Menu).edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center).offset(0.0, -8.0).interactive(true),
    );
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev));
    let hit_b = sys.active_popup().expect("popup").accessories[0].child_hits[1];
    let (bx, by) = (hit_b.x + hit_b.width * 0.5, hit_b.y + hit_b.height * 0.5);
    let popup = sys.active_popup().expect("popup");
    let (rx, ry) = (popup.origin_x + 20.0, popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5);
    let row = sys.scrub_target(rx, ry);
    assert!(matches!(row, Some(ScrubTarget::Host(_))), "{row:?}");
    assert_eq!(sys.scrub_target(rx + 4.0, ry), row, "a row keeps its token");
    assert_eq!(sys.scrub_target(bx, by), Some(ScrubTarget::Node(btn_b)));
    assert_eq!(sys.scrub_target(1.0, 1.0), None);

    // The layer paints what the scene's cascade resolves for the control, e.g. its `:active` rule.
    let red = |active: bool| {
        let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
        let mut layer = crate::ContextMenuPaintLayer::new();
        layer.prepare(&sys, &store, true, |id| VisualSnapshot {
            background: if active && id == btn_b { Rgba::rgb(255, 0, 0).into() } else { Rgba::rgb(0, 0, 255).into() },
            ..VisualSnapshot::default()
        });
        layer.paint(surface.canvas(), 1.0);
        let px = surface.image_snapshot().peek_pixels().expect("pixels").get_color((bx as i32, hit_b.y as i32 + 3));
        px.r() > 200 && px.b() < 60
    };
    assert!(red(true) && !red(false));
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
    use nativeview_context_menu::{flatten_menu_level_sized, MenuActionAttributes, MenuElementSize, MenuIconRenderingMode, MenuItemState, MenuNode};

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
        layout_rows(kinds, 14, PanelMetrics { touch: false, is_rtl })
    };
    let (ltr, rtl) = (cells(false), cells(true));
    for (i, (l, r)) in ltr.rows.iter().zip(&rtl.rows).enumerate() {
        assert!((l.x + r.x + r.width - ltr.width).abs() < 0.01, "cell {i} is mirrored");
        assert_eq!(hit_row(&rtl.rows, (0.0, 0.0, rtl.width, 200.0), r.x + 2.0, r.y + 2.0), Some(i));
    }
    assert!(rtl.rows[0].x > rtl.rows[2].x);
}
