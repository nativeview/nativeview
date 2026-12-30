//! Regression tests for inline paragraph `:active` text-color repainting, cascade preservation
//! across unrelated commits/plugins/frame-hooks, RTL plain + cascade placement, overhanging
//! `overflow: visible` lifted trigger badges, `CompositorTableSystem` cache invalidation, and
//! disabled-ancestor rejection.

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventSet, InteractionEvent, NV_POINTER_TYPE_TOUCH, PointerEventInput,
    ScrubTarget, SurfaceId, TimestampUs,
};
use nativeview_backend_skia::{
    CompositorFrameHook, CompositorTableSystem, InteractionState, PaintLayer, SkiaBackend,
    StyleRule, StyleRules,
};
use nativeview_context_menu::{
    AccessoryAlignment, AccessoryEdge, AccessoryLocation, ContextMenuSpec, ContextMenuValue,
    MenuAccessory, MenuAction, MenuSubmenu,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Direction, FlexDirection, Interaction, Layout, Overflow, Position, Responsive, TextContent,
    Typography, Visual,
};
use nativeview_tables::{RowPatch, StylePatchExt};

use crate::{ContextMenuPaintLayer, ContextMenuSkiaSystem};

#[test]
fn subtree_repaint_only_updates_inline_paragraph_active_text_color() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (trigger, acc, btn, span) = (tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, acc]);
    tx.set_children(acc, &[btn]);
    tx.set_children(btn, &[span]);
    tx.edit::<Layout>(acc)
        .flex_direction(FlexDirection::Row)
        .width(Length::points(120.0))
        .height(Length::points(40.0));
    tx.edit::<Layout>(btn).flex_grow(1.0);
    tx.edit::<TextContent>(btn);
    tx.edit::<Visual>(btn).background(Rgba::WHITE);
    tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
    tx.edit::<TextContent>(span).text("████");
    tx.edit::<Interaction>(span).listen(InteractionEvent::Press);
    tx.edit::<Typography>(span).color(Rgba::rgb(255, 255, 255));
    tx.edit::<Visual>(span).background(Rgba::rgb(0, 0, 220));
    let active_red = StyleRules::new(vec![StyleRule::state(
        InteractionState::ACTIVE,
        RowPatch::new().bg(ColorRgba::rgb(230, 0, 0)),
    )]);
    tx.edit::<Responsive>(span).style_rules(Some(&active_red));

    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()]).accessory(
        MenuAccessory::new(acc)
            .location(AccessoryLocation::Menu)
            .edge(AccessoryEdge::Top)
            .alignment(AccessoryAlignment::Center)
            .interactive(true),
    );
    ContextMenuValue {
        spec: Some(spec),
        deferred_resolution: None,
        disabled: false,
        label: String::new(),
        dismiss_revision: 0,
    }
    .write(&mut tx, trigger);
    tx.commit_into(&mut changes);
    assert!(store.is_inline_context_root(btn) && store.is_inline(span), "btn must be an inline context root with inline span");

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 200.0, 200.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, false,
    ));
    let acc_placed = sys.active_popup().expect("open").accessories[0].clone();
    let mut layer = ContextMenuPaintLayer::new();
    let mut paint_counts = |backend: &SkiaBackend| {
        let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
        surface.canvas().clear(skia_safe::Color::WHITE);
        layer.prepare_with_backend(&sys, backend, &store, false);
        layer.paint(surface.canvas(), 1.0);
        let img = surface.image_snapshot();
        let px = img.peek_pixels().expect("pixels");
        let (mut red_px, mut blue_px) = (0usize, 0usize);
        for y in (acc_placed.y as i32)..((acc_placed.y + acc_placed.height) as i32) {
            for x in (acc_placed.x as i32)..((acc_placed.x + acc_placed.width) as i32) {
                let c = px.get_color((x, y));
                if c.r() > 160 && c.b() < 80 { red_px += 1; }
                if c.b() > 160 && c.r() < 80 { blue_px += 1; }
            }
        }
        (red_px, blue_px)
    };

    // Initial paint: blue inline text (zero red pixels).
    let (r0, b0) = paint_counts(&backend);
    assert!(b0 > 0 && r0 == 0, "inactive inline span must paint blue: red={r0}, blue={b0}");

    // Activate inline span via touch scrub (paint-only => SubtreeRepaintOnly, layout epoch unchanged!).
    let layout_ep_before = backend.layout_tree().scene().interaction_layout_epoch();
    let mut raw = EventBatchBuf::with_capacity(4, 0);
    let mut out = EventBatchBuf::with_capacity(8, 0);
    raw.push_pointer_scrub(
        PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(SurfaceId::ROOT, NodeId::NULL, TimestampUs(2), InteractionEvent::PointerDown, 200.0, 200.0)
        },
        None,
    );
    let d = raw.as_validated().get(0).expect("down");
    let _ = backend.layout_tree_mut().scene_mut().resolve_scrub_pointer(&store, &d, EventSet::EMPTY, &mut out);
    raw.clear();
    out.clear();
    raw.push_pointer_scrub(
        PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(SurfaceId::ROOT, NodeId::NULL, TimestampUs(10), InteractionEvent::PointerMove, 220.0, 220.0)
        },
        Some(ScrubTarget::Node(span)),
    );
    let m = raw.as_validated().get(0).expect("move");
    let _ = backend.layout_tree_mut().scene_mut().resolve_scrub_pointer(&store, &m, EventSet::EMPTY, &mut out);
    assert_eq!(backend.layout_tree().scene().interaction_layout_epoch(), layout_ep_before, "color-only inline rule must stay on SubtreeRepaintOnly");

    let (r1, b1) = paint_counts(&backend);
    assert!(r1 > 0 && b1 == 0, "SubtreeRepaintOnly must recompile inline paragraph to red: red={r1}, blue={b1}");
}

#[test]
fn unrelated_commit_and_frame_hook_tick_preserve_open_cascading_submenu() {
    struct TickHook(std::sync::Arc<std::sync::atomic::AtomicU64>);
    impl CompositorFrameHook for TickHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: &dyn Fn(NodeId) -> nativeview_backend_skia::NodeTargets) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: &dyn Fn(NodeId) -> nativeview_backend_skia::NodeTargets) {}
        fn advance(&mut self, _: f32) -> bool { false }
        fn needs_next_frame(&self) -> bool { false }
        fn set_reduce_animations(&mut self, _: bool) -> bool { false }
        fn overrides_epoch(&self) -> Option<u64> {
            Some(self.0.load(std::sync::atomic::Ordering::Relaxed))
        }
        fn reset(&mut self) {}
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (trigger, unrelated) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[trigger, unrelated]);
    tx.edit::<Layout>(trigger).width(Length::points(120.0)).height(Length::points(40.0));
    tx.edit::<Layout>(unrelated).width(Length::points(40.0)).height(Length::points(40.0));
    tx.edit::<Visual>(unrelated).background(Rgba::rgb(10, 20, 30));
    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(10, "Share", vec![MenuAction::new(11, "Copy Link").into()]).into(),
        MenuAction::new(2, "Delete").into(),
    ]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }
        .write(&mut tx, trigger);
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    let tick_epoch = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
    backend.register_frame_hook(TickHook(std::sync::Arc::clone(&tick_epoch)));
    backend.commit(&store, &changes).expect("commit");

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 100.0, 100.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, false,
    ));
    let popup = sys.active_popup().expect("open");
    let sub_y = popup.origin_y + popup.rows[0].y + popup.rows[0].height * 0.5;
    assert!(sys.handle_pointer_move_at(popup.origin_x + 40.0, sub_y, 1000));
    assert!(sys.active_popup().expect("cascade").cascade.is_some(), "submenu cascade must open on hover");

    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare_with_backend(&sys, &backend, &store, false);

    // 1. Unrelated store commit + post-commit sync + prepare_with_backend must keep cascade open!
    let mut ch2 = ChangeSet::default();
    let mut tx2 = store.tx();
    tx2.edit::<Visual>(unrelated).background(Rgba::rgb(90, 80, 70));
    tx2.commit_into(&mut ch2);
    backend.commit(&store, &ch2).expect("unrelated commit");
    let mut ev2 = EventBatchBuf::new();
    let _ = sys.sync_from_store_in_backend(&backend, &store, SurfaceId::ROOT, TimestampUs(20), &mut ev2);
    layer.prepare_with_backend(&sys, &backend, &store, false);
    assert!(sys.active_popup().expect("after commit").cascade.is_some(), "unrelated store commit must not dismiss cascade");

    // 2. Animation frame-hook tick + prepare_with_backend must also keep cascade open!
    tick_epoch.store(2, std::sync::atomic::Ordering::Relaxed);
    layer.prepare_with_backend(&sys, &backend, &store, false);
    assert!(sys.active_popup().expect("after motion tick").cascade.is_some(), "frame-hook tick must not dismiss cascade");
}

#[test]
fn rtl_plain_menu_and_cascading_submenu_open_left_and_flip_right_at_left_edge() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let trigger = tx.create();
    tx.set_children(NodeId::ROOT, &[trigger]);
    tx.edit::<Layout>(trigger).direction(Direction::Rtl);
    let spec = ContextMenuSpec::new(vec![
        MenuSubmenu::new(10, "المزيد", vec![MenuAction::new(11, "نسخ").into()]).into(),
        MenuAction::new(2, "حذف").into(),
    ]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }
        .write(&mut tx, trigger);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    // 1. RTL plain menu at x=600 opens to the LEFT of anchor (origin_x + width == 600).
    assert!(sys.open_for_ancestor(&store, trigger, 600.0, 120.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, false));
    let p_mid = sys.active_popup().expect("rtl mid");
    assert!((p_mid.origin_x + p_mid.width - 600.0).abs() < 1.0, "RTL menu opens left of cursor: {p_mid:?}");
    // Hovering submenu opens cascade to the LEFT of parent panel!
    let sub_y = p_mid.origin_y + p_mid.rows[0].y + p_mid.rows[0].height * 0.5;
    assert!(sys.handle_pointer_move_at(p_mid.origin_x + 40.0, sub_y, 100));
    let cas_left = sys.active_popup().expect("rtl cascade").cascade.expect("cascade open");
    assert!(cas_left.origin_x + cas_left.width <= p_mid.origin_x + 3.0, "RTL cascade opens left of parent: {cas_left:?}");

    // 2. Near the left edge (x=40), plain RTL menu flips right, and its cascade also flips right!
    assert!(sys.open_for_ancestor(&store, trigger, 40.0, 120.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(2), &mut ev, false));
    let p_edge = sys.active_popup().expect("rtl left edge");
    assert!((p_edge.origin_x - 40.0).abs() < 1.0, "RTL menu near left edge flips right: {p_edge:?}");
    let sub_y2 = p_edge.origin_y + p_edge.rows[0].y + p_edge.rows[0].height * 0.5;
    assert!(sys.handle_pointer_move_at(p_edge.origin_x + 40.0, sub_y2, 200));
    let cas_right = sys.active_popup().expect("rtl flipped cascade").cascade.expect("flipped cascade");
    assert!(cas_right.origin_x >= p_edge.origin_x + p_edge.width - 3.0, "RTL cascade near left edge flips right: {cas_right:?}");
}

#[test]
fn lifted_trigger_overhanging_badge_paints_unclipped_and_disabled_ancestor_blocks_open() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (wrapper, trigger, badge) = (tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[wrapper]);
    tx.set_children(wrapper, &[trigger]);
    tx.set_children(trigger, &[badge]);
    tx.edit::<Layout>(wrapper).width(Length::points(800.0)).height(Length::points(600.0));
    tx.edit::<Layout>(trigger)
        .position(Position::Absolute)
        .inset_left(Length::points(120.0))
        .inset_top(Length::points(140.0))
        .width(Length::points(120.0))
        .height(Length::points(44.0));
    tx.edit::<Visual>(trigger)
        .background(Rgba::rgb(20, 40, 80))
        .overflow_x(Overflow::Visible)
        .overflow_y(Overflow::Visible);
    // Floating badge overhanging 12px above the top-right corner of `trigger`.
    tx.edit::<Layout>(badge)
        .position(Position::Absolute)
        .inset_left(Length::points(112.0))
        .inset_top(Length::points(-12.0))
        .width(Length::points(20.0))
        .height(Length::points(20.0));
    tx.edit::<Visual>(badge).background(Rgba::rgb(255, 60, 0));

    let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()]);
    ContextMenuValue { spec: Some(spec), deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0 }
        .write(&mut tx, trigger);
    tx.commit_into(&mut changes);

    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");

    let sys = ContextMenuSkiaSystem::new();
    let mut ev = EventBatchBuf::new();
    assert!(sys.open_for_ancestor_in_backend(
        &backend, &store, trigger, 150.0, 160.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(1), &mut ev, true,
    ));
    let pv = sys.active_popup().expect("open").preview.expect("implicit lift");
    let mut surface = skia_safe::surfaces::raster_n32_premul((800, 600)).expect("surface");
    let mut layer = ContextMenuPaintLayer::new();
    layer.prepare_with_backend(&sys, &backend, &store, false);
    layer.paint(surface.canvas(), 1.0);
    // Sample overhanging badge pixel 6px ABOVE `pv.y`: must NOT be culled by `root_rect`!
    let px = surface.image_snapshot().peek_pixels().expect("pixels")
        .get_color(((pv.x + 122.0) as i32, (pv.y - 6.0) as i32));
    assert!(px.r() > 200 && px.b() < 40, "overhanging overflow:visible badge must not be culled: {px:?}");

    // `remove_node` closes and updates paint layer cleanly on next prepare.
    sys.remove_node(trigger);
    layer.prepare_with_backend(&sys, &backend, &store, false);
    assert!(!layer.is_active(), "remove_node must deactivate paint layer");

    // Disabled ancestor blocks `open_for_ancestor` symmetrically with `context_menu_listener_target`.
    let mut tx_dis = store.tx();
    tx_dis.edit::<Interaction>(wrapper).disabled(true);
    tx_dis.commit_into(&mut ChangeSet::default());
    assert!(!sys.open_for_ancestor(&store, trigger, 150.0, 160.0, 800.0, 600.0, SurfaceId::ROOT, TimestampUs(2), &mut ev, false));
}

#[test]
fn context_menus_stay_inside_the_innermost_open_popover() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};

    for touch in [false, true] {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let (row, popover, child, hit) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[row]);
        tx.set_children(row, &[popover]);
        tx.set_children(popover, &[child]);
        tx.set_children(child, &[hit]);
        tx.edit::<Overlay>(popover).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        let menu = ContextMenuValue {
            spec: Some(ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()])),
            deferred_resolution: None, disabled: false, label: String::new(), dismiss_revision: 0,
        };
        menu.write(&mut tx, row);
        tx.commit_into(&mut ChangeSet::default());

        let open = |store: &NodeStore, expected: Option<NodeId>| {
            let sys = ContextMenuSkiaSystem::new();
            let mut events = EventBatchBuf::new();
            let opened = sys.open_for_ancestor(
                store, hit, 100., 100., 800., 600., SurfaceId::ROOT, TimestampUs(1), &mut events, touch,
            );
            assert_eq!(sys.active_popup().map(|p| p.node()), expected);
            assert_eq!(opened, expected.is_some());
        };
        open(&store, None);
        let mut tx = store.tx();
        menu.write(&mut tx, popover);
        tx.commit_into(&mut ChangeSet::default());
        open(&store, Some(popover));
        let mut tx = store.tx();
        tx.edit::<Overlay>(child).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.commit_into(&mut ChangeSet::default());
        open(&store, None);
        let mut tx = store.tx();
        menu.write(&mut tx, hit);
        tx.commit_into(&mut ChangeSet::default());
        open(&store, Some(hit));
    }
}
