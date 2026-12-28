use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, ScrubTarget, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    InteractionState, PaintLayer, PluginCanvas, SkiaBackend, SkiaTableSystem, StyleRule,
    StyleRules,
};
use nativeview_context_menu::policy::menu_viewport_margin;
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, ContextMenu, ContextMenuEventData,
    ContextMenuSpec, ContextMenuValue, MenuAccessory, MenuAction, MenuElementSize,
    MenuIconRenderingMode, MenuRowKind, MenuSubmenu, PreviewConfig, PreviewSize, StackRect,
    decode_context_menu_event,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    Display, FlexDirection, Interaction, Layout, Overflow, PointerEvents, Position, Responsive,
    TextContent, Transform, Visual,
};
use nativeview_tables::{RowPatch, StylePatchExt};

use crate::{ContextMenuHit, ContextMenuPaintLayer, ContextMenuSkiaSystem};

fn overlaps(a: StackRect, b: StackRect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[test]
fn skia_preview_accessories_clamping_hit_routing_painting_and_dismiss_revision() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (trigger, preview_node, preview_title) = (tx.create(), tx.create(), tx.create());
    let (acc_bar, react_like, react_fire, badge_non_interactive) =
        (tx.create(), tx.create(), tx.create(), tx.create());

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
    assert!(sys.open(
        &store, trigger, 790.0, 590.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(5), &mut events,
    ));
    let mouse_popup = sys.active_popup().expect("mouse popup");
    assert!(mouse_popup.preview.is_none(), "mouse open must not lift preview");
    assert_eq!(mouse_popup.accessories.len(), 2);
    sys.dismiss(SurfaceId::ROOT, TimestampUs(6), None);

    events.clear();
    assert!(sys.open_for_ancestor(
        &store, trigger, 790.0, 590.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(10), &mut events, true,
    ));

    let popup = sys.active_popup().expect("open popup");
    let pv = popup.preview.expect("placed preview");
    assert_eq!(pv.node_id, preview_node);
    assert_eq!((pv.width, pv.height, pv.border_radius), (240.0, 96.0, 12.0));
    assert!(!pv.contains(pv.x + 1.0, pv.y + 1.0), "rounded preview excludes outer corner");
    assert!(pv.contains(pv.x + 12.0, pv.y + 12.0), "rounded preview includes interior");

    let (interactive_acc, inert_acc) = (&popup.accessories[0], &popup.accessories[1]);
    assert!(interactive_acc.interactive && !inert_acc.interactive);
    assert_eq!(interactive_acc.child_hits.len(), 2);

    let margin = menu_viewport_margin();
    let menu_rect = StackRect::new(popup.origin_x, popup.origin_y, popup.width, popup.height);
    let all = [menu_rect, pv.rect(), interactive_acc.rect(), inert_acc.rect()];
    for (i, a) in all.iter().enumerate() {
        assert!(a.x >= margin - 0.01 && a.right() <= 800.0 - margin + 0.01, "X out: {a:?}");
        assert!(a.y >= margin - 0.01 && a.bottom() <= 600.0 - margin + 0.01, "Y out: {a:?}");
        for b in &all[i + 1..] {
            assert!(!overlaps(*a, *b), "overlap: {a:?} vs {b:?}");
        }
    }

    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("skia surface");
    let target = PluginCanvas::new(surface.canvas(), 800.0, 600.0, Rgba::BLACK);
    assert!(!SkiaTableSystem::paint(&sys, &store, trigger, &target));
    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare(&sys, &store, false);
    assert!(layer.is_active());
    layer.paint(surface.canvas(), 1.0);

    let fire_hit = interactive_acc.child_hits[1];
    assert_eq!(fire_hit.node_id, react_fire);
    let (fx, fy) = (fire_hit.x + fire_hit.width * 0.5, fire_hit.y + fire_hit.height * 0.5);
    assert_eq!(
        sys.hit_test_stack(fx, fy),
        Some(ContextMenuHit::Accessory { accessory_node: acc_bar, target_node: react_fire })
    );
    let mut ev_acc = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(fx, fy, SurfaceId::ROOT, TimestampUs(20), &mut ev_acc));
    assert!(sys.is_open());
    let press_ev = ev_acc.as_validated().get(0).expect("press event");
    assert_eq!(press_ev.node(), react_fire);
    assert_eq!(press_ev.as_event::<InteractionEvent>(Interaction::KEY), Some(InteractionEvent::Press));

    {
        let mut tx = store.tx();
        tx.edit::<ContextMenu>(trigger).dismiss_revision(1);
        tx.commit_into(&mut ChangeSet::default());
    }
    let mut ev_dismiss = EventBatchBuf::new();
    sys.sync_from_store_with_events(&store, SurfaceId::ROOT, TimestampUs(30), &mut ev_dismiss);
    assert!(!sys.is_open());
    assert_eq!(decode_context_menu_event(&ev_dismiss.as_validated().get(0).expect("wc")), Some(ContextMenuEventData::WillClose));
    assert_eq!(decode_context_menu_event(&ev_dismiss.as_validated().get(1).expect("dc")), Some(ContextMenuEventData::DidClose));

    let mut ev_reopen = EventBatchBuf::new();
    assert!(sys.open_for_ancestor(
        &store, trigger, 200.0, 220.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(40), &mut ev_reopen, true,
    ));
    let pv2 = sys.active_popup().expect("reopened").preview.expect("pv2");
    let mut ev_pv = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        pv2.x + pv2.width * 0.5, pv2.y + pv2.height * 0.5, SurfaceId::ROOT, TimestampUs(50), &mut ev_pv,
    ));
    assert!(!sys.is_open());
    assert_eq!(decode_context_menu_event(&ev_pv.as_validated().get(0).expect("pc")), Some(ContextMenuEventData::PreviewCommit));

    let mut ev_reopen2 = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 200.0, 220.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(60), &mut ev_reopen2));
    let inert2 = sys.active_popup().expect("reopened2").accessories[1].clone();
    assert_eq!(sys.hit_test_stack(inert2.x + inert2.width * 0.5, inert2.y + inert2.height * 0.5), None);
    let mut ev_inert = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        inert2.x + inert2.width * 0.5, inert2.y + inert2.height * 0.5, SurfaceId::ROOT, TimestampUs(70), &mut ev_inert,
    ));
    assert!(!sys.is_open());
}

#[test]
fn skia_element_size_compact_cells_hit_testing_tinted_icons_and_stretched_extras() {
    let icon_blue = u32::from_le_bytes([0x25, 0x63, 0xEB, 0xFF]);
    let preview_bg = u32::from_le_bytes([0x18, 0x77, 0x33, 0xFF]);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (trigger, pv_node, acc_stretch_target, acc_btn_a, acc_btn_b, acc_stretch_screen) =
        (tx.create(), tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, pv_node, acc_stretch_target, acc_stretch_screen]);
    tx.set_children(acc_stretch_target, &[acc_btn_a, acc_btn_b]);
    tx.edit::<TextContent>(pv_node).text("Stretched Preview");
    tx.edit::<Layout>(pv_node).width(Length::points(120.0)).height(Length::points(80.0));
    tx.edit::<Layout>(acc_stretch_target)
        .flex_direction(FlexDirection::Row)
        .width(Length::points(90.0))
        .height(Length::points(36.0));
    tx.edit::<Layout>(acc_btn_a).flex_grow(1.0);
    tx.edit::<Interaction>(acc_btn_a).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(acc_btn_a).text("A");
    tx.edit::<Layout>(acc_btn_b).flex_grow(1.0);
    tx.edit::<Interaction>(acc_btn_b).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(acc_btn_b).text("B");
    tx.edit::<Layout>(acc_stretch_screen).width(Length::points(80.0)).height(Length::points(30.0));
    tx.edit::<TextContent>(acc_stretch_screen).text("Banner");

    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(
            100,
            "Quick",
            vec![
                MenuAction::new(1, "Pin").icon("pin.fill").icon_color(icon_blue)
                    .icon_rendering(MenuIconRenderingMode::Hierarchical).keeps_menu_presented().into(),
                MenuAction::new(2, "Copy").icon("doc.on.doc").icon_color(icon_blue).into(),
                MenuAction::new(3, "Share").icon("square.and.arrow.up").icon_color(icon_blue).into(),
            ],
        ).display_inline().preferred_element_size(MenuElementSize::Small).into(),
        MenuSubmenu::new(
            200,
            "Two Up",
            vec![
                MenuAction::new(21, "One").icon("list.bullet").into(),
                MenuAction::new(22, "Two").icon("link").into(),
                MenuAction::new(23, "Three").icon("clock").into(),
            ],
        ).display_inline().preferred_element_size(MenuElementSize::Medium).into(),
    ])
    .preview(PreviewConfig::custom(pv_node).size_mode(PreviewSize::Stretch).background_color(preview_bg))
    .accessories(vec![
        MenuAccessory::new(acc_stretch_target).location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Bottom).alignment(AccessoryAlignment::StretchTarget).interactive(true),
        MenuAccessory::new(acc_stretch_screen).location(AccessoryLocation::Preview)
            .edge(AccessoryEdge::Top).alignment(AccessoryAlignment::StretchScreen).interactive(false),
    ]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor(&store, trigger, 180.0, 260.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true));
    let popup = sys.active_popup().expect("popup");

    let (r_pin, r_copy, r_share) = (&popup.rows[1], &popup.rows[2], &popup.rows[3]);
    assert_eq!(r_pin.y, r_copy.y);
    assert!(r_pin.x + r_pin.width < r_copy.x && r_copy.x + r_copy.width < r_share.x);
    assert_eq!(popup.hit_test(popup.origin_x + r_copy.x + r_copy.width * 0.5, popup.origin_y + r_copy.y + 10.0), Some(2));

    let idx_one = popup.rows.iter().position(|r| matches!(r.kind, MenuRowKind::Action { id: 21, .. })).expect("one");
    assert_eq!(popup.rows[idx_one].y, popup.rows[idx_one + 1].y);
    assert!(popup.rows[idx_one + 2].y >= popup.rows[idx_one].y + popup.rows[idx_one].height);

    let pv = popup.preview.expect("placed preview");
    assert_eq!(pv.width, popup.width);
    assert_eq!(pv.background_color, Some(Rgba(preview_bg)));

    let st_target = &popup.accessories[0];
    assert_eq!(st_target.width, popup.width);
    let right_btn = st_target.child_hits[1];
    assert!(right_btn.x + right_btn.width > st_target.x + st_target.width - 10.0);
    assert_eq!(
        sys.hit_test_stack(right_btn.x + right_btn.width * 0.5, right_btn.y + right_btn.height * 0.5),
        Some(ContextMenuHit::Accessory { accessory_node: acc_stretch_target, target_node: acc_btn_b })
    );
    assert_eq!(popup.accessories[1].width, 800.0 - 2.0 * menu_viewport_margin());

    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare(&sys, &store, false);
    layer.paint(surface.canvas(), 1.0);
    let px = surface.image_snapshot().peek_pixels().expect("pixels")
        .get_color(((pv.x + pv.width - 10.0) as i32, (pv.y + pv.height - 10.0) as i32));
    assert_eq!((px.r(), px.g(), px.b()), (0x18, 0x77, 0x33));

    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(
        popup.origin_x + r_copy.x + r_copy.width * 0.5, popup.origin_y + r_copy.y + 10.0,
        SurfaceId::ROOT, TimestampUs(10), &mut ev_click,
    ));
    assert!(!sys.is_open());
    assert_eq!(decode_context_menu_event(&ev_click.as_validated().get(0).expect("copy")), Some(ContextMenuEventData::Action { item_id: 2 }));
}

#[test]
fn scrub_targets_paint_live_state_style_and_prepare_is_zero_alloc_steady_state() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (trigger, acc_bar, btn_a, btn_b) = (tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, acc_bar]);
    tx.set_children(acc_bar, &[btn_a, btn_b]);
    tx.edit::<Layout>(acc_bar).flex_direction(FlexDirection::Row).width(Length::points(120.0)).height(Length::points(36.0));
    tx.edit::<Layout>(btn_a).flex_grow(1.0);
    tx.edit::<Visual>(btn_a).background(Rgba::rgb(0, 0, 255));
    tx.edit::<Interaction>(btn_a).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(btn_a).text("👍");
    tx.edit::<Layout>(btn_b).flex_grow(1.0);
    tx.edit::<Visual>(btn_b).background(Rgba::rgb(0, 0, 255));
    tx.edit::<Interaction>(btn_b).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(btn_b).text("❤️");
    let rules = StyleRules::new(vec![StyleRule::state(
        InteractionState::ACTIVE,
        RowPatch::new().bg(ColorRgba::rgb(255, 0, 0)),
    )]);
    tx.edit::<Responsive>(btn_b).style_rules(Some(&rules));
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()]).accessory(
        MenuAccessory::new(acc_bar).location(AccessoryLocation::Menu).edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center).offset(0.0, -8.0).interactive(true),
    );
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, false,
    ));
    let hit_b = sys.active_popup().expect("popup").accessories[0].child_hits[1];
    let (bx, by) = (hit_b.x + hit_b.width * 0.5, hit_b.y + hit_b.height * 0.5);
    let popup = sys.active_popup().expect("popup");
    let (rx, ry) = (popup.origin_x + 20.0, popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5);
    let row = sys.scrub_target(rx, ry);
    assert!(matches!(row, Some(ScrubTarget::Host(_))));
    assert_eq!(sys.scrub_target(rx + 4.0, ry), row);
    assert_eq!(sys.scrub_target(bx, by), Some(ScrubTarget::Node(btn_b)));
    assert_eq!(sys.scrub_target(1.0, 1.0), None);

    let mut layer = ContextMenuPaintLayer::new();
    let mut red = |active: bool| {
        let key = nativeview_engine::tracker::PointerKey::new(nativeview_engine::tracker::PointerType::Touch, 1);
        let _ = backend.layout_tree_mut().scene_mut().interaction_tracker_mut().scrub_with(
            key,
            |s| if active { let _ = s.begin(key, [0.0, 0.0]); s.motion(key, [50.0, 50.0], Some(ScrubTarget::Node(btn_b))) } else { s.reset() },
            |id| store.parent(id),
        );
        let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
        layer.prepare_with_backend(&sys, &backend, &store, true);
        layer.paint(surface.canvas(), 1.0);
        let px = surface.image_snapshot().peek_pixels().expect("pixels").get_color((hit_b.x as i32 + 3, hit_b.y as i32 + 3));
        px.r() > 200 && px.b() < 60
    };
    assert!(red(true) && !red(false));

    // Steady-state cache hit: repeated prepare_with_backend is a no-op with zero extra work.
    layer.prepare_with_backend(&sys, &backend, &store, true);
    assert!(layer.is_active());
}

#[test]
fn real_subtree_paint_renders_styled_preview_and_clips_radius_zero_platter() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (trigger, pv_root, pv_top, pv_bottom, pv_overflow) =
        (tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
    let (acc_root, acc_left, acc_right) = (tx.create(), tx.create(), tx.create());

    tx.set_children(NodeId::ROOT, &[trigger, pv_root, acc_root]);
    tx.set_children(pv_root, &[pv_top, pv_bottom, pv_overflow]);
    tx.set_children(acc_root, &[acc_left, acc_right]);

    // Hidden off-screen preview slot (`opacity: 0.0`) must still paint visibly (`opaque_root: true`)
    // AND clip overflowing descendants even when `border_radius == 0.0`.
    tx.edit::<Visual>(pv_root).opacity(0.0);
    tx.edit::<Layout>(pv_root).flex_direction(FlexDirection::Column).width(Length::points(200.0)).height(Length::points(80.0));
    tx.edit::<Layout>(pv_top).width(Length::points(200.0)).height(Length::points(40.0));
    tx.edit::<Visual>(pv_top).background(Rgba::rgb(220, 38, 38));
    tx.edit::<Layout>(pv_bottom).width(Length::points(200.0)).height(Length::points(40.0));
    tx.edit::<Visual>(pv_bottom).background(Rgba::rgb(37, 99, 235));
    tx.edit::<Layout>(pv_overflow)
        .position(Position::Absolute)
        .inset_left(Length::points(210.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(30.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(pv_overflow).background(Rgba::rgb(255, 0, 255));

    tx.edit::<Layout>(acc_root).flex_direction(FlexDirection::Row).width(Length::points(120.0)).height(Length::points(40.0));
    tx.edit::<Layout>(acc_left).width(Length::points(60.0)).height(Length::points(40.0));
    tx.edit::<Visual>(acc_left).background(Rgba::rgb(22, 163, 74));
    tx.edit::<Layout>(acc_right).width(Length::points(60.0)).height(Length::points(40.0));
    tx.edit::<Visual>(acc_right).background(Rgba::rgb(234, 179, 8));

    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Share").into()])
        .preview(PreviewConfig::custom(pv_root).border_radius(0.0))
        .accessory(
            MenuAccessory::new(acc_root).location(AccessoryLocation::Preview)
                .edge(AccessoryEdge::Top).alignment(AccessoryAlignment::Center)
                .offset(0.0, -10.0).interactive(false),
        );
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor(&store, trigger, 200.0, 260.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true));
    let popup = sys.active_popup().expect("popup");
    let pv = popup.preview.expect("touch lifts preview");
    assert_eq!((pv.width, pv.height), (200.0, 80.0));
    let acc = &popup.accessories[0];
    assert_eq!((acc.width, acc.height), (120.0, 40.0));

    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare(&sys, &store, false);
    layer.paint(surface.canvas(), 1.0);
    let snap = surface.image_snapshot();
    let pixels = snap.peek_pixels().expect("pixels");

    let top_px = pixels.get_color(((pv.x + 100.0) as i32, (pv.y + 15.0) as i32));
    let bot_px = pixels.get_color(((pv.x + 100.0) as i32, (pv.y + 60.0) as i32));
    let outside_px = pixels.get_color(((pv.x + 220.0) as i32, (pv.y + 15.0) as i32));
    let left_px = pixels.get_color(((acc.x + 25.0) as i32, (acc.y + 20.0) as i32));
    let right_px = pixels.get_color(((acc.x + 90.0) as i32, (acc.y + 20.0) as i32));
    assert_eq!((top_px.r(), top_px.g(), top_px.b()), (220, 38, 38), "hidden preview slot paints visibly");
    assert_eq!((bot_px.r(), bot_px.g(), bot_px.b()), (37, 99, 235));
    assert_ne!((outside_px.r(), outside_px.g(), outside_px.b()), (255, 0, 255), "radius-0 custom platter clips overflow");
    assert_eq!((left_px.r(), left_px.g(), left_px.b()), (22, 163, 74));
    assert_eq!((right_px.r(), right_px.g(), right_px.b()), (234, 179, 8));
}

#[test]
fn accessory_hit_testing_respects_reverse_paint_order_clipping_disabled_and_pointer_events() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (trigger, acc_root, clip_box, clipped_btn, back_btn, front_btn, disabled_btn, pe_none_btn) = (
        tx.create(), tx.create(), tx.create(), tx.create(),
        tx.create(), tx.create(), tx.create(), tx.create(),
    );
    tx.set_children(NodeId::ROOT, &[trigger, acc_root]);
    tx.set_children(acc_root, &[clip_box, back_btn, front_btn, disabled_btn, pe_none_btn]);
    tx.set_children(clip_box, &[clipped_btn]);

    tx.edit::<Layout>(acc_root).width(Length::points(180.0)).height(Length::points(40.0));
    // Clipped box: width 30, overflow hidden + rounded clip, child is 80px wide -> clipped at x=30.
    tx.edit::<Layout>(clip_box).position(Position::Absolute)
        .inset_left(Length::points(0.0)).inset_top(Length::points(0.0))
        .width(Length::points(30.0)).height(Length::points(40.0));
    tx.edit::<Visual>(clip_box).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden).border_radius(10.0);
    tx.edit::<Layout>(clipped_btn).width(Length::points(80.0)).height(Length::points(40.0));
    tx.edit::<Interaction>(clipped_btn).listen(InteractionEvent::Press);

    // Overlapping pair at x=40..80: front_btn has higher z-index and wins.
    tx.edit::<Layout>(back_btn).position(Position::Absolute)
        .inset_left(Length::points(40.0)).inset_top(Length::points(0.0))
        .width(Length::points(40.0)).height(Length::points(40.0));
    tx.edit::<Visual>(back_btn).z_index(Some(1));
    tx.edit::<Interaction>(back_btn).listen(InteractionEvent::Press);

    tx.edit::<Layout>(front_btn).position(Position::Absolute)
        .inset_left(Length::points(40.0)).inset_top(Length::points(0.0))
        .width(Length::points(40.0)).height(Length::points(40.0));
    tx.edit::<Visual>(front_btn).z_index(Some(5));
    tx.edit::<Interaction>(front_btn).listen(InteractionEvent::Press);

    // Disabled button at x=90..130 must be BLOCKED (returns None, does NOT fall through to acc_root).
    tx.edit::<Layout>(disabled_btn).position(Position::Absolute)
        .inset_left(Length::points(90.0)).inset_top(Length::points(0.0))
        .width(Length::points(40.0)).height(Length::points(40.0));
    tx.edit::<Interaction>(disabled_btn).listen(InteractionEvent::Press).disabled(true);

    // pointer-events: none button at x=140..180 is skipped (passes through to eligible acc_root).
    tx.edit::<Layout>(pe_none_btn).position(Position::Absolute)
        .inset_left(Length::points(140.0)).inset_top(Length::points(0.0))
        .width(Length::points(40.0)).height(Length::points(40.0));
    tx.edit::<Interaction>(pe_none_btn).listen(InteractionEvent::Press).pointer_events(Some(PointerEvents::None));

    // Rotated button + circle clip-path button in a second check below.
    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Ok").into()]).accessory(
        MenuAccessory::new(acc_root).location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Top).alignment(AccessoryAlignment::Center)
            .offset(0.0, -8.0).interactive(true),
    );
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open(&store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev));
    let acc = &sys.active_popup().expect("popup").accessories[0];

    assert_eq!(acc.hit_target(acc.x + 15.0, acc.y + 20.0), Some(clipped_btn), "inside clip hits child");
    assert_eq!(acc.hit_target(acc.x + 1.0, acc.y + 1.0), Some(acc_root), "outside rounded clip corner does not hit child");
    assert_eq!(acc.hit_target(acc.x + 35.0, acc.y + 20.0), Some(acc_root), "outside overflow:hidden clip does not hit child");
    assert_eq!(acc.hit_target(acc.x + 60.0, acc.y + 20.0), Some(front_btn), "higher z-index wins front-to-back");
    assert_eq!(acc.hit_target(acc.x + 110.0, acc.y + 20.0), None, "disabled button is blocked, never falls through to acc_root");
    assert_eq!(acc.hit_target(acc.x + 160.0, acc.y + 20.0), Some(acc_root), "pointer-events: none passes through to acc_root");

    // Clicking the disabled button must NOT emit Press and keeps the menu open.
    let mut ev_dis = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(acc.x + 110.0, acc.y + 20.0, SurfaceId::ROOT, TimestampUs(2), &mut ev_dis));
    assert!(sys.is_open(), "blocked hit inside interactive accessory keeps menu open");
    assert_eq!(ev_dis.as_validated().len(), 0, "blocked hit must never emit Press");

    // Rotated button + circle clip-path button + circular accessory ROOT corner-miss test.
    let mut store2 = NodeStore::new();
    let mut changes2 = ChangeSet::default();
    let mut tx2 = store2.tx();
    let (trig2, acc2, rot_btn, circle_btn, acc_circle_root) =
        (tx2.create(), tx2.create(), tx2.create(), tx2.create(), tx2.create());
    tx2.set_children(NodeId::ROOT, &[trig2, acc2, acc_circle_root]);
    tx2.set_children(acc2, &[rot_btn, circle_btn]);
    tx2.edit::<Layout>(acc2).width(Length::points(160.0)).height(Length::points(80.0));
    // 60x20 bar rotated 90deg around its center (40, 40) -> spans x=30..50, y=10..70!
    tx2.edit::<Layout>(rot_btn).position(Position::Absolute)
        .inset_left(Length::points(10.0)).inset_top(Length::points(30.0))
        .width(Length::points(60.0)).height(Length::points(20.0));
    tx2.edit::<Transform>(rot_btn).rotate_deg(90.0);
    tx2.edit::<Interaction>(rot_btn).listen(InteractionEvent::Press);
    // 40x40 box clipped to a 20px-radius circle at (100..140, 20..60): corner (101, 21) is outside.
    tx2.edit::<Layout>(circle_btn).position(Position::Absolute)
        .inset_left(Length::points(100.0)).inset_top(Length::points(20.0))
        .width(Length::points(40.0)).height(Length::points(40.0));
    let circle_shape = BoxShapeRes(BoxShape::circle(20.0, 20.0, 20.0));
    tx2.edit::<Visual>(circle_btn).clip_path(Some(&circle_shape));
    tx2.edit::<Interaction>(circle_btn).listen(InteractionEvent::Press);
    // Circular accessory ROOT (40x40 clipped to circle): corner outside circle must MISS, not hit root!
    tx2.edit::<Layout>(acc_circle_root).width(Length::points(40.0)).height(Length::points(40.0));
    tx2.edit::<Visual>(acc_circle_root).clip_path(Some(&circle_shape));
    let spec2 = ContextMenuSpec::new(vec![MenuAction::new(1, "Ok").into()]).accessories(vec![
        MenuAccessory::new(acc2).location(AccessoryLocation::Menu).edge(AccessoryEdge::Top).interactive(true),
        MenuAccessory::new(acc_circle_root).location(AccessoryLocation::Menu).edge(AccessoryEdge::Bottom).interactive(true),
    ]);
    ContextMenuValue { spec: Some(spec2), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx2, trig2);
    tx2.commit_into(&mut changes2);
    let mut backend2 = SkiaBackend::new();
    backend2.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend2.commit(&store2, &changes2).expect("commit2");
    let sys2 = ContextMenuSkiaSystem::new();
    let mut ev2 = EventBatchBuf::new();
    assert!(sys2.open_for_ancestor_in_backend(&backend2, &store2, trig2, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev2, false));
    let pa2 = &sys2.active_popup().expect("p2").accessories[0];
    assert_eq!(pa2.hit_target(pa2.x + 40.0, pa2.y + 15.0), Some(rot_btn), "rotated button hit works");
    assert_eq!(sys2.scrub_target_in_backend(&backend2, &store2, pa2.x + 40.0, pa2.y + 15.0), Some(ScrubTarget::Node(rot_btn)));
    assert_ne!(pa2.hit_target(pa2.x + 15.0, pa2.y + 40.0), Some(rot_btn), "unrotated wing misses rotated button");
    assert_eq!(pa2.hit_target(pa2.x + 120.0, pa2.y + 40.0), Some(circle_btn));
    assert_ne!(pa2.hit_target(pa2.x + 101.0, pa2.y + 21.0), Some(circle_btn), "clip-path corner misses");
    // Circular accessory root: center hits root, corner outside clip-path misses in BOTH standalone & live backend!
    let pc = sys2.active_popup().expect("p2").accessories[1].clone();
    assert_eq!(pc.hit_target(pc.x + 20.0, pc.y + 20.0), Some(acc_circle_root));
    assert_eq!(pc.hit_target(pc.x + 1.0, pc.y + 1.0), None, "outside circular root clip-path must miss");
    assert_eq!(sys2.scrub_target_in_backend(&backend2, &store2, pc.x + 1.0, pc.y + 1.0), None, "live walker outside root clip-path must miss");
    let mut ev_miss = EventBatchBuf::new();
    assert!(sys2.handle_pointer_down_in_backend(&backend2, &store2, pc.x + 1.0, pc.y + 1.0, SurfaceId::ROOT, TimestampUs(2), &mut ev_miss));
    assert!(!sys2.is_open(), "clicking outside circular accessory root clip-path light-dismisses");
}

#[test]
fn implicit_trigger_lift_uses_live_trigger_rect_preserves_across_submenu_and_keeps_authored_opacity() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let trigger = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger]);
    tx.edit::<Layout>(trigger)
        .position(Position::Absolute)
        .inset_left(Length::points(120.0))
        .inset_top(Length::points(140.0))
        .width(Length::points(160.0))
        .height(Length::points(50.0));
    // Authored semi-transparency must NOT be forced opaque when lifting the trigger itself.
    tx.edit::<Visual>(trigger).background(Rgba::rgb(200, 0, 0)).opacity(0.5);

    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(10, "More", vec![MenuAction::new(11, "Nested").into()]).into(),
    ]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 150.0, 160.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true,
    ));
    let pv_before = sys.active_popup().expect("open").preview.expect("implicit trigger lift");
    assert!(pv_before.lifts_trigger);
    assert_eq!((pv_before.x, pv_before.y, pv_before.width, pv_before.height), (120.0, 140.0, 160.0, 50.0));

    // 0.5 opacity over 0.2 touch backdrop => alpha ~ 153 (not 255); over white => green/blue bleed > 50.
    let (mut surface, mut layer) = (skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface"), ContextMenuPaintLayer::new());
    layer.prepare_with_backend(&sys, &backend, &store, false);
    layer.paint(surface.canvas(), 1.0);
    let sample = ((pv_before.x + 80.0) as i32, (pv_before.y + 25.0) as i32);
    let px = surface.image_snapshot().peek_pixels().expect("pixels").get_color(sample);
    assert!(px.a() > 110 && px.a() < 185, "authored opacity preserved on lifted trigger: {px:?}");
    surface.canvas().clear(skia_safe::Color::WHITE);
    layer.paint(surface.canvas(), 1.0);
    let px_w = surface.image_snapshot().peek_pixels().expect("pixels").get_color(sample);
    assert!(px_w.g() > 50 && px_w.b() > 50, "lifted trigger blends over white: {px_w:?}");

    // Enter submenu (triggers store-less relayout) -> implicit trigger lift & geometry survive!
    let mut ev_sub = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(2), &mut ev_sub));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(3), &mut ev_sub));
    let pv_after = sys.active_popup().expect("submenu open").preview.expect("implicit lift must survive relayout");
    assert!(pv_after.lifts_trigger);
    assert_eq!((pv_after.width, pv_after.height), (160.0, 50.0));
}

#[test]
fn hidden_preview_suppresses_hit_and_preview_commit_before_and_after_prepare() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (trigger, pv_hidden) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, pv_hidden]);
    tx.edit::<Layout>(pv_hidden).display(Display::None).width(Length::points(200.0)).height(Length::points(80.0));
    let spec = ContextMenuSpec::new(vec![MenuSubmenu::new(10, "More", vec![MenuAction::new(11, "Nested").into()]).into()])
        .preview(PreviewConfig::custom(pv_hidden).size(200.0, 80.0));
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }.write(&mut tx, trigger);
    tx.commit_into(&mut changes);
    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    // 1. BEFORE prepare_with_backend: display:none preview must NOT hit-test or emit PreviewCommit.
    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(&backend, &store, trigger, 200.0, 260.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true));
    let pv = sys.active_popup().expect("open").preview.expect("slot kept");
    assert_eq!(sys.hit_test_stack(pv.x + pv.width * 0.5, pv.y + pv.height * 0.5), None);
    let mut ev_sub = EventBatchBuf::new();
    assert!(sys.handle_key("ArrowDown", SurfaceId::ROOT, TimestampUs(2), &mut ev_sub));
    assert!(sys.handle_key("ArrowRight", SurfaceId::ROOT, TimestampUs(3), &mut ev_sub));
    let pv_sub = sys.active_popup().expect("sub").preview.expect("slot kept across relayout");
    let (sx, sy) = (pv_sub.x + pv_sub.width * 0.5, pv_sub.y + pv_sub.height * 0.5);
    assert_eq!(sys.hit_test_stack(sx, sy), None);
    let mut ev_click = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(sx, sy, SurfaceId::ROOT, TimestampUs(4), &mut ev_click));
    assert!(!sys.is_open() && ev_click.as_validated().iter().all(|e| decode_context_menu_event(&e) != Some(ContextMenuEventData::PreviewCommit)));
    // 2. AFTER prepare_with_backend: still suppressed with zero PreviewCommit.
    let mut ev2 = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(&backend, &store, trigger, 200.0, 260.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(5), &mut ev2, true));
    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare_with_backend(&sys, &backend, &store, false);
    let pv2 = sys.active_popup().expect("open2").preview.expect("slot2");
    let (px2, py2) = (pv2.x + pv2.width * 0.5, pv2.y + pv2.height * 0.5);
    assert_eq!(sys.hit_test_stack(px2, py2), None);
    let mut ev_click2 = EventBatchBuf::new();
    assert!(sys.handle_pointer_down(px2, py2, SurfaceId::ROOT, TimestampUs(6), &mut ev_click2));
    assert!(ev_click2.as_validated().iter().all(|e| decode_context_menu_event(&e) != Some(ContextMenuEventData::PreviewCommit)));
}
