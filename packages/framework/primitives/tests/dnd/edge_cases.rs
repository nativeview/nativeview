//! Regression tests for malformed/NaN config sanitization, non-backdated layout/scroll hover
//! timers, auto-scroll demand/step consistency, shared pending-touch drift checks, and measured
//! padding/gap + 2D grid last-column wrap settlement trajectories.

use nativeview_abi::{NodeId, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_primitives::dnd::{
    compute_auto_scroll_velocity, AutoScrollConfig, ContainerDescriptor, DndAxis, DndContainerId,
    DndEvent, DndItemId, DndPoint, DndRect, DragDropConfig, DragDropEngine, DropPosition,
    ItemDescriptor, PointerActivationConfig, ScrollContainerState, ScrollStep,
};

fn v_scroll(cid: DndContainerId, rect: DndRect, scroll_y: f32, content_height: f32) -> ScrollContainerState {
    ScrollContainerState {
        container_id: cid,
        node_id: NodeId::NULL,
        viewport_rect: rect,
        scroll_x: 0.0,
        scroll_y,
        content_width: rect.width,
        content_height,
        allow_x: false,
        allow_y: true,
        rtl: false,
        nesting_depth: 0,
        header: 0.0,
    }
}

fn zero_steps<const N: usize>() -> [ScrollStep; N] {
    [ScrollStep {
        container_id: DndContainerId::NULL,
        node_id: NodeId::NULL,
        next_scroll_x: 0.0,
        next_scroll_y: 0.0,
        dx: 0.0,
        dy: 0.0,
    }; N]
}

#[test]
fn malformed_nan_and_negative_configs_never_panic_and_produce_finite_poses() {
    let bad = DragDropConfig {
        activation: PointerActivationConfig {
            distance_px: f32::NAN,
            pen_distance_px: f32::NEG_INFINITY,
            touch_long_press_ms: 200,
            touch_move_tolerance_px: -5.0,
        },
        auto_scroll: AutoScrollConfig {
            enabled: true,
            edge_zone_px: f32::NAN,
            max_speed_px_per_sec: f32::NEG_INFINITY,
            acceleration_exponent: f32::NAN,
        },
        lift_scale: f32::NAN,
        max_tilt_deg: f32::NAN,
        ..DragDropConfig::new()
    };

    let mut engine = DragDropEngine::new(bad);
    let cid = DndContainerId::of("c");
    let mut c = ContainerDescriptor::new(cid, "C");
    c.rect = DndRect::new(0.0, 0.0, 300.0, 300.0);
    engine.register_container(c);
    let iid = DndItemId::of("i");
    let mut item = ItemDescriptor::new(iid, cid, 0, "I");
    item.rect = DndRect::new(10.0, 10.0, 120.0, 48.0);
    engine.register_item(item);

    // Also test set_config with raw NaN / negative values.
    engine.set_config(DragDropConfig {
        max_tilt_deg: -12.0,
        lift_scale: -2.0,
        ..bad
    });

    engine.pointer_down(iid, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(30.0, 30.0), 10);
    engine.pointer_move(1, DndPoint::new(150.0, 30.0), 26);
    let pose = engine.overlay_pose();
    assert!(pose.visible);
    assert!(pose.scale.is_finite() && pose.scale > 0.0);
    assert!(pose.tilt_deg.is_finite());

    let sc = v_scroll(cid, DndRect::new(0.0, 0.0, 200.0, 200.0), 0.0, 800.0);
    let (vx, vy) = compute_auto_scroll_velocity(DndPoint::new(50.0, 195.0), &sc, bad.auto_scroll);
    assert!(vx.is_finite() && vy.is_finite());
}

#[test]
fn layout_and_scroll_retarget_do_not_backdate_hover_expand_deadlines() {
    let mut engine = DragDropEngine::new(
        DragDropConfig::new()
            .hover_expand_delay_ms(500)
            .activation(PointerActivationConfig::new().distance_px(0.0)),
    );
    let cid = DndContainerId::of("list");
    let mut c = ContainerDescriptor::new(cid, "List");
    c.rect = DndRect::new(0.0, 0.0, 240.0, 300.0);
    c.scroll = Some(v_scroll(cid, c.rect, 0.0, 1200.0));
    engine.register_container(c);

    let card = DndItemId::of("card");
    let mut it_card = ItemDescriptor::new(card, cid, 0, "Card");
    it_card.rect = DndRect::new(10.0, 10.0, 220.0, 50.0);
    engine.register_item(it_card);

    let folder = DndItemId::of("folder");
    let mut it_folder = ItemDescriptor::new(folder, cid, 1, "Folder");
    it_folder.collapsible = true;
    it_folder.rect = DndRect::new(10.0, 400.0, 220.0, 50.0);
    engine.register_item(it_folder);

    // Move pointer at t=100ms over empty area (y=150).
    engine.pointer_down(card, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 25.0), 80);
    engine.pointer_move(1, DndPoint::new(50.0, 150.0), 100);

    // At t=1000ms, host scroll shifts `folder` (y=400..450) up by 275px to y=125..175 under pointer!
    let ev = engine.update_container_scroll_at(cid, 0.0, 275.0, 240.0, 1200.0, 1_000);
    assert!(matches!(ev, Some(DndEvent::DragOver { hit: Some(h), .. }) if h.item == Some(folder)));

    // Hover timer MUST start at 1000ms (deadline 1500ms), NOT backdated to 100ms (deadline 600ms)!
    let mut steps = zero_steps::<4>();
    assert_eq!(engine.tick(1_016, &mut steps).hover_expand, None);
    assert_eq!(engine.tick(1_499, &mut steps).hover_expand, None);
    assert_eq!(engine.tick(1_500, &mut steps).hover_expand, Some(folder.0));
}

#[test]
fn auto_scroll_demand_and_step_emission_are_dimensionally_consistent() {
    let cfg = DragDropConfig::new()
        .activation(PointerActivationConfig::new().distance_px(0.0))
        .auto_scroll(AutoScrollConfig::new().edge_zone_px(48.0).max_speed_px_per_sec(720.0));
    let mut engine = DragDropEngine::new(cfg);
    let cid = DndContainerId::of("scroll");
    let mut c = ContainerDescriptor::new(cid, "Scroll");
    c.rect = DndRect::new(0.0, 0.0, 240.0, 400.0);
    c.scroll = Some(v_scroll(cid, c.rect, 0.0, 2000.0));
    engine.register_container(c);
    let card = DndItemId::of("c0");
    let mut it = ItemDescriptor::new(card, cid, 0, "C0");
    it.rect = DndRect::new(10.0, 10.0, 220.0, 50.0);
    engine.register_item(it);

    engine.pointer_down(card, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 25.0), 10);
    let mut steps = zero_steps::<4>();
    let mut t = 100u64;

    // Sweep right across the outer boundary of the 48px bottom edge band (dist 0.05..47.95px).
    for dist_hundredths in [5u32, 10, 50, 200, 1000, 3500, 4500, 4700, 4750, 4790, 4799] {
        let dist = dist_hundredths as f32 * 0.01;
        let y = 400.0 - dist;
        engine.pointer_move(1, DndPoint::new(50.0, y), t);
        let demand = engine.next_tick_demand(t);
        t += 16;
        let out = engine.tick(t, &mut steps);
        if matches!(demand, TickDemand::NextFrame) {
            assert!(
                out.scroll_count > 0,
                "NextFrame auto-scroll demand at dist={dist} must always emit >0 scroll steps"
            );
        }
        t += 16;
    }
}

#[test]
fn pending_touch_tick_rechecks_updated_drift_tolerance() {
    let mut engine = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new()
            .touch_long_press_ms(250)
            .touch_move_tolerance_px(8.0),
    ));
    let cid = DndContainerId::of("c");
    let mut c = ContainerDescriptor::new(cid, "C");
    c.rect = DndRect::new(0.0, 0.0, 200.0, 200.0);
    engine.register_container(c);
    let iid = DndItemId::of("i");
    let mut it = ItemDescriptor::new(iid, cid, 0, "I");
    it.rect = DndRect::new(10.0, 10.0, 180.0, 50.0);
    engine.register_item(it);

    engine.pointer_down(iid, 1, NV_POINTER_TYPE_TOUCH, DndPoint::new(50.0, 30.0), 100);
    // Drift 4px (allowed under initial 8px tolerance).
    engine.pointer_move(1, DndPoint::new(54.0, 30.0), 150);
    // Tighten tolerance dynamically to 2px BEFORE the 250ms deadline matures.
    engine.set_config(DragDropConfig::new().activation(
        PointerActivationConfig::new()
            .touch_long_press_ms(250)
            .touch_move_tolerance_px(2.0),
    ));
    let mut steps = zero_steps::<2>();
    let out = engine.tick(400, &mut steps);
    assert!(!out.activated, "tick() must cancel drifted touch after tolerance tightened");
    assert!(!engine.is_dragging());
    assert_eq!(engine.next_tick_demand(400), TickDemand::Idle);
}

#[test]
fn settlement_uses_measured_padding_gap_dragged_height_and_grid_last_column_wrap() {
    let mut engine = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let src = DndContainerId::of("src");
    let dst = DndContainerId::of("dst");
    let empty = DndContainerId::of("empty");

    let mut c_src = ContainerDescriptor::new(src, "Src");
    c_src.rect = DndRect::new(0.0, 0.0, 200.0, 400.0);
    engine.register_container(c_src);
    let mut c_dst = ContainerDescriptor::new(dst, "Dst");
    c_dst.rect = DndRect::new(220.0, 0.0, 240.0, 400.0);
    engine.register_container(c_dst);
    let mut c_empty = ContainerDescriptor::new(empty, "Empty");
    c_empty.rect = DndRect::new(480.0, 0.0, 200.0, 400.0);
    engine.register_container(c_empty);

    // Small 40px-tall dragged item in `src` (padding 12px).
    let small = DndItemId::of("small");
    let mut it_s = ItemDescriptor::new(small, src, 0, "Small");
    it_s.rect = DndRect::new(12.0, 12.0, 176.0, 40.0);
    engine.register_item(it_s);

    // Two items in `dst` with 14px measured vertical gap and a tall 160px second card!
    let mut d0 = ItemDescriptor::new(DndItemId::of("d0"), dst, 0, "D0");
    d0.rect = DndRect::new(232.0, 12.0, 216.0, 50.0);
    engine.register_item(d0);
    let mut d1 = ItemDescriptor::new(DndItemId::of("d1"), dst, 1, "D1");
    d1.rect = DndRect::new(232.0, 76.0, 216.0, 160.0); // 76 - (12 + 50) = 14px gap
    engine.register_item(d1);

    // Drop `small` (h=40) After `d1` (y=76..236, w=216, h=160) -> must settle at (232, 236+14=250, 216, 40)!
    engine.pointer_down(small, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 10);
    engine.pointer_move(1, DndPoint::new(300.0, 210.0), 26);
    assert!(matches!(
        engine.pointer_up(1, DndPoint::new(300.0, 210.0), 40),
        Some(DndEvent::DragEnd { position: DropPosition::After, .. })
    ));
    let mut steps = zero_steps::<2>();
    let mut last_rect = DndRect::ZERO;
    for t in (56..=1500).step_by(16) {
        let out = engine.tick(t, &mut steps);
        let p = engine.overlay_pose();
        if p.visible {
            last_rect = p.rect;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!((last_rect.y - 250.0).abs() < 2.0, "expected y=250 (measured 14px gap), got {last_rect:?}");
    assert!((last_rect.height - 40.0).abs() < 2.0, "expected dragged height=40, got {last_rect:?}");
    assert!((last_rect.width - 216.0).abs() < 2.0, "expected destination slot width=216, got {last_rect:?}");

    // 2D Grid last-column `After` wrap: drop from `src` After `w1` (last col of row 0) -> wraps to row 1 col 0!
    let gid = DndContainerId::of("grid");
    let mut gc = ContainerDescriptor::new(gid, "Grid");
    gc.axis = DndAxis::Grid;
    gc.rect = DndRect::new(0.0, 500.0, 226.0, 236.0); // 8px pad + 100 + 10 gap + 100 + 8px pad = 226
    engine.register_container(gc);
    for (idx, (id, x, y)) in [
        ("g0", 8.0, 508.0),
        ("g1", 118.0, 508.0),
        ("g2", 8.0, 618.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut it = ItemDescriptor::new(DndItemId::of(id), gid, idx, id);
        it.rect = DndRect::new(x, y, 100.0, 100.0);
        engine.register_item(it);
    }
    let tile = DndItemId::of("tile");
    let mut it_tile = ItemDescriptor::new(tile, src, 1, "Tile");
    it_tile.rect = DndRect::new(12.0, 64.0, 100.0, 100.0);
    engine.register_item(it_tile);

    engine.pointer_down(tile, 2, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 100.0), 2_000);
    engine.pointer_move(2, DndPoint::new(200.0, 558.0), 2_016); // right half of g1 -> After
    assert!(matches!(
        engine.pointer_up(2, DndPoint::new(200.0, 558.0), 2_032),
        Some(DndEvent::DragEnd { position: DropPosition::After, to_container, .. }) if to_container == gid
    ));
    let mut wrapped_rect = DndRect::ZERO;
    for t in (2_048..=3_600).step_by(16) {
        let out = engine.tick(t, &mut steps);
        let p = engine.overlay_pose();
        if p.visible {
            wrapped_rect = p.rect;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!(
        (wrapped_rect.x - 8.0).abs() < 2.0 && (wrapped_rect.y - 618.0).abs() < 2.0,
        "last-column grid After must wrap to (8, 618) honoring pad=8 & row_gap=10, got {wrapped_rect:?}"
    );
}

#[test]
fn large_offset_high_refresh_auto_scroll_accumulates_and_reaches_idle() {
    let base_scroll = 1_048_576.0_f32;
    for (label, frame_ms) in [("60Hz", 16u64), ("120Hz", 8u64), ("240Hz", 4u64)] {
        let cfg = DragDropConfig::new()
            .activation(PointerActivationConfig::new().distance_px(0.0))
            .auto_scroll(AutoScrollConfig::new().edge_zone_px(48.0).max_speed_px_per_sec(720.0));
        let mut engine = DragDropEngine::new(cfg);
        let cid = DndContainerId::of("huge");
        let mut c = ContainerDescriptor::new(cid, "Huge");
        c.rect = DndRect::new(0.0, 0.0, 240.0, 400.0);
        c.scroll = Some(v_scroll(cid, c.rect, base_scroll, base_scroll + 400.0 + 1.0));
        engine.register_container(c);
        let iid = DndItemId::of("row");
        let mut it = ItemDescriptor::new(iid, cid, 0, "Row");
        it.rect = DndRect::new(10.0, 10.0, 220.0, 40.0);
        engine.register_item(it);

        // Outer edge band where speed is ~2.8 px/s (sub-ULP per frame at 60, 120, and 240 Hz at 2^20!).
        engine.pointer_down(iid, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 20.0), 10);
        engine.pointer_move(1, DndPoint::new(50.0, 353.5), 20);
        assert_eq!(engine.next_tick_demand(20), TickDemand::NextFrame, "{label}: must demand ticks");

        let mut steps = zero_steps::<4>();
        let mut total_dy = 0.0_f32;
        let mut t = 20u64;
        for _ in 0..400 {
            t += frame_ms;
            let out = engine.tick(t, &mut steps);
            for s in &steps[..out.scroll_count] {
                total_dy += s.dy;
            }
            if engine.next_tick_demand(t) == TickDemand::Idle {
                break;
            }
        }
        assert!(
            (total_dy - 1.0).abs() < 1e-3,
            "{label}: expected full 1.0px accumulated scroll at offset 1_048_576, got {total_dy}"
        );
        assert_eq!(
            engine.next_tick_demand(t),
            TickDemand::Idle,
            "{label}: demand must drop to Idle once clamped at max_scroll_y"
        );
    }
}

#[test]
fn measured_post_drop_rect_overrides_fallback_before_first_settlement_frame() {
    let mut engine = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let src = DndContainerId::of("src");
    let dst = DndContainerId::of("dst");
    let mut c_src = ContainerDescriptor::new(src, "Src");
    c_src.rect = DndRect::new(0.0, 0.0, 200.0, 300.0);
    engine.register_container(c_src);
    let mut c_dst = ContainerDescriptor::new(dst, "Dst");
    c_dst.rect = DndRect::new(220.0, 0.0, 240.0, 400.0);
    engine.register_container(c_dst);

    let item = DndItemId::of("card");
    let mut it = ItemDescriptor::new(item, src, 0, "Card");
    it.rect = DndRect::new(10.0, 10.0, 180.0, 48.0);
    engine.register_item(it);

    engine.pointer_down(item, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 30.0), 10);
    engine.pointer_move(1, DndPoint::new(300.0, 50.0), 26);
    assert!(matches!(
        engine.pointer_up(1, DndPoint::new(300.0, 50.0), 40),
        Some(DndEvent::DragEnd { to_container, .. }) if to_container == dst
    ));

    // Host layout reports exact post-drop rect (with custom border/padding/height) BEFORE tick 1!
    let measured = DndRect::new(244.0, 312.0, 192.0, 64.0);
    engine.update_item_rect_at(item, measured, 44);

    let mut steps = zero_steps::<2>();
    let mut last_rect = DndRect::ZERO;
    for t in (56..=1500).step_by(16) {
        let out = engine.tick(t, &mut steps);
        let p = engine.overlay_pose();
        if p.visible {
            last_rect = p.rect;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!(
        (last_rect.x - measured.x).abs() < 2.0
            && (last_rect.y - measured.y).abs() < 2.0
            && (last_rect.width - measured.width).abs() < 2.0
            && (last_rect.height - measured.height).abs() < 2.0,
        "settlement must converge to exact host-measured rect {measured:?}, got {last_rect:?}"
    );
}

#[test]
fn delayed_destination_measurement_survives_zero_displacement_and_rejects_stale_source() {
    let mut engine = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let src = DndContainerId::of("src");
    let dst = DndContainerId::of("dst");
    let mut c_src = ContainerDescriptor::new(src, "Src");
    c_src.rect = DndRect::new(0.0, 0.0, 200.0, 300.0);
    engine.register_container(c_src);
    let mut c_dst = ContainerDescriptor::new(dst, "Dst");
    c_dst.rect = DndRect::new(220.0, 0.0, 240.0, 400.0);
    engine.register_container(c_dst);

    let item = DndItemId::of("card");
    let origin = DndRect::new(0.0, 0.0, 180.0, 48.0);
    let src_node = NodeId::new(10, 1);
    let dst_node = NodeId::new(20, 1);
    let src_tok = engine.alloc_registration_token();
    let dst_tok = engine.alloc_registration_token();
    let mut it = ItemDescriptor::new(item, src, 0, "Card");
    it.node_id = src_node;
    it.rect = origin;
    engine.register_item_owned(it, src_tok);

    // Prior tick at t=100ms followed by a long idle gap before release at t=1000ms!
    let mut steps = zero_steps::<2>();
    let _ = engine.tick(100, &mut steps);
    engine.pointer_down(item, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(10.0, 10.0), 800);
    engine.pointer_move(1, DndPoint::new(230.0, 10.0), 820);
    // Pause > 100ms so release velocity is strictly 0.0; release at 1000ms (900ms after prior tick!).
    assert!(matches!(
        engine.pointer_up(1, DndPoint::new(230.0, 10.0), 1_000),
        Some(DndEvent::DragEnd { to_container, .. }) if to_container == dst
    ));

    // Tick 1 (t=1016): anchored to release_ms=1000 (16ms elapsed, NOT 100ms clamped!), stays alive!
    let out1 = engine.tick(1_016, &mut steps);
    assert!(!out1.drop_settled, "settlement must survive prior idle gap and wait for delayed layout");
    assert!(engine.overlay_pose().visible);

    // Identity-based stale source rejection BEFORE mutating registry OR settlement!
    let shifted_stale = DndRect::new(0.0, 45.0, 180.0, 48.0);
    engine.update_item_rect_from(item, Some(src), src_node, shifted_stale, 1_020);
    assert_eq!(engine.item_rect(item), Some(origin), "stale source layout must NOT mutate registry");
    assert!(engine.overlay_pose().visible);
    assert!((engine.overlay_pose().rect.x - 220.0).abs() < 2.0);

    // Destination mounts BEFORE old source disposes -> even if the old source's reactive effect
    // reruns with superseded `src_tok`, it is rejected AND `unregister_item_if(src_tok)` cannot
    // remove the newer destination registration!
    let real_dst = DndRect::new(252.0, 148.0, 196.0, 56.0);
    let mut moved_it = ItemDescriptor::new(item, dst, 0, "Card");
    moved_it.node_id = dst_node;
    moved_it.rect = real_dst;
    engine.register_item_owned(moved_it, dst_tok);
    let mut stale_rerun = ItemDescriptor::new(item, src, 0, "Card");
    stale_rerun.node_id = src_node;
    stale_rerun.rect = shifted_stale;
    engine.register_item_owned(stale_rerun, src_tok);
    assert_eq!(engine.unregister_item_if(item, src_tok, 1_021), (false, None));
    assert_eq!(engine.item_rect(item), Some(real_dst), "superseded source effect/cleanup must keep destination entry");
    // Late stale callback from old `src_node` after re-registration must NOT overwrite registry!
    engine.update_item_rect_from(item, Some(src), src_node, shifted_stale, 1_022);
    assert_eq!(engine.item_rect(item), Some(real_dst));
    engine.update_item_rect_from(item, Some(dst), dst_node, real_dst, 1_024);

    let mut last_rect = DndRect::ZERO;
    for t in (1_040..=2_800).step_by(16) {
        let out = engine.tick(t, &mut steps);
        let p = engine.overlay_pose();
        if p.visible {
            last_rect = p.rect;
        }
        if out.drop_settled {
            break;
        }
    }
    assert!(
        (last_rect.x - real_dst.x).abs() < 2.0
            && (last_rect.y - real_dst.y).abs() < 2.0
            && (last_rect.height - real_dst.height).abs() < 2.0,
        "delayed destination rect {real_dst:?} must drive settlement, got {last_rect:?}"
    );

    // Nonzero-displacement release -> destination measurement arriving after tick 1 preserves
    // signed live spring velocity (moving leftward from x=370 toward x=220), AND late stale
    // source callback AFTER the 2-frame wait window expires cannot redirect the flight back to src!
    let mut vel_eng = DragDropEngine::new(DragDropConfig::new().activation(
        PointerActivationConfig::new().distance_px(0.0),
    ));
    let mut vs = ContainerDescriptor::new(src, "Src");
    vs.rect = DndRect::new(0.0, 0.0, 200.0, 300.0);
    vel_eng.register_container(vs);
    let mut vd = ContainerDescriptor::new(dst, "Dst");
    vd.rect = DndRect::new(220.0, 0.0, 240.0, 400.0);
    vel_eng.register_container(vd);
    let mut vit = ItemDescriptor::new(item, src, 0, "Card");
    vit.rect = origin;
    vel_eng.register_item(vit);
    vel_eng.pointer_down(item, 2, NV_POINTER_TYPE_MOUSE, DndPoint::new(10.0, 10.0), 10);
    vel_eng.pointer_move(2, DndPoint::new(380.0, 200.0), 26); // +6000 px/s rightward fling velocity!
    vel_eng.pointer_up(2, DndPoint::new(380.0, 200.0), 40);
    let _ = vel_eng.tick(56, &mut steps);
    let pose_t1 = vel_eng.overlay_pose().rect;
    let moved_rect = DndRect::new(220.0, 12.0, 180.0, 48.0);
    let mut vit_moved = ItemDescriptor::new(item, dst, 0, "Card");
    vit_moved.rect = moved_rect;
    vel_eng.register_item(vit_moved);
    vel_eng.update_item_rect_from(item, Some(dst), NodeId::NULL, moved_rect, 60);
    let _ = vel_eng.tick(72, &mut steps);
    let pose_t2 = vel_eng.overlay_pose().rect;
    // Signed velocity continuation: a restarted-from-rest spring from x>370 toward x=220 would
    // pull leftward (< 0), whereas preserving the +6000 px/s rightward momentum continues rightward (+X)!
    assert!(
        pose_t2.x - pose_t1.x > 5.0,
        "retarget after tick 1 must preserve live rightward fling velocity: t1={pose_t1:?} t2={pose_t2:?}"
    );
    // Tick past the 2-frame wait window (t=88) and send a late stale source callback:
    // must NOT mutate registry OR redirect the ongoing cross-container flight back to src!
    let _ = vel_eng.tick(88, &mut steps);
    vel_eng.update_item_rect_from(item, Some(src), NodeId::NULL, shifted_stale, 92);
    assert_eq!(vel_eng.item_rect(item), Some(moved_rect));
    let mut settled_rect = DndRect::ZERO;
    for t in (104..=2_000).step_by(16) {
        let out = vel_eng.tick(t, &mut steps);
        let p = vel_eng.overlay_pose();
        if p.visible { settled_rect = p.rect; }
        if out.drop_settled { break; }
    }
    assert!((settled_rect.x - 220.0).abs() < 2.0, "late stale source must not pull flight back to src: {settled_rect:?}");

    // Pure vertical velocity fling at zero displacement has ZERO horizontal distortion!
    vel_eng.pointer_down(item, 3, NV_POINTER_TYPE_MOUSE, DndPoint::new(230.0, 22.0), 3_000);
    vel_eng.pointer_move(3, DndPoint::new(230.0, 32.0), 3_016);
    vel_eng.pointer_move(3, DndPoint::new(230.0, 22.0), 3_032);
    vel_eng.pointer_up(3, DndPoint::new(230.0, 22.0), 3_032);
    let _ = vel_eng.tick(3_048, &mut steps);
    let p_vert = vel_eng.overlay_pose();
    assert!(p_vert.visible && (p_vert.rect.x - 220.0).abs() < 1e-3 && (p_vert.rect.y - 12.0).abs() > 0.5, "pure vertical fling must overshoot vertically with x=220, got {p_vert:?}");
}

#[test]
fn sub_epsilon_scroll_offset_5e_minus_7_reaches_zero_and_idle() {
    let mut engine = DragDropEngine::new(
        DragDropConfig::new()
            .activation(PointerActivationConfig::new().distance_px(0.0))
            .auto_scroll(AutoScrollConfig::new().edge_zone_px(48.0).max_speed_px_per_sec(720.0)),
    );
    let cid = DndContainerId::of("tiny");
    let mut c = ContainerDescriptor::new(cid, "Tiny");
    c.rect = DndRect::new(0.0, 0.0, 240.0, 400.0);
    c.scroll = Some(v_scroll(cid, c.rect, 5e-7_f32, 1200.0));
    engine.register_container(c);
    let iid = DndItemId::of("row");
    let mut it = ItemDescriptor::new(iid, cid, 0, "Row");
    it.rect = DndRect::new(10.0, 10.0, 220.0, 40.0);
    engine.register_item(it);

    engine.pointer_down(iid, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 20.0), 10);
    engine.pointer_move(1, DndPoint::new(50.0, 10.0), 20); // upward edge demand
    assert_eq!(engine.next_tick_demand(20), TickDemand::NextFrame);

    let mut steps = zero_steps::<2>();
    let out = engine.tick(36, &mut steps);
    assert_eq!(out.scroll_count, 1, "5e-7 upward step must be emitted instead of discarded");
    assert_eq!(steps[0].next_scroll_y, 0.0);
    assert_eq!(engine.next_tick_demand(36), TickDemand::Idle);
}

#[test]
fn item_only_reregistration_preserves_fractional_auto_scroll_remainder() {
    let base_scroll = 1_048_576.0_f32;
    let mut engine = DragDropEngine::new(
        DragDropConfig::new()
            .activation(PointerActivationConfig::new().distance_px(0.0))
            .auto_scroll(AutoScrollConfig::new().edge_zone_px(48.0).max_speed_px_per_sec(720.0)),
    );
    let cid = DndContainerId::of("huge-re");
    let mut c = ContainerDescriptor::new(cid, "Huge");
    c.rect = DndRect::new(0.0, 0.0, 240.0, 400.0);
    c.scroll = Some(v_scroll(cid, c.rect, base_scroll, base_scroll + 400.0 + 1.0));
    engine.register_container(c);
    let iid = DndItemId::of("row");
    let mut it = ItemDescriptor::new(iid, cid, 0, "Row");
    it.rect = DndRect::new(10.0, 10.0, 220.0, 40.0);
    engine.register_item(it);

    engine.pointer_down(iid, 1, NV_POINTER_TYPE_MOUSE, DndPoint::new(50.0, 20.0), 10);
    engine.pointer_move(1, DndPoint::new(50.0, 353.5), 20);

    let mut steps = zero_steps::<4>();
    let mut total_dy = 0.0_f32;
    let mut t = 20u64;
    for i in 0..400u64 {
        t += 4; // 240 Hz
        let out = engine.tick(t, &mut steps);
        for s in &steps[..out.scroll_count] {
            total_dy += s.dy;
        }
        // Trigger an item-only cache rebuild on every tick!
        let mut sibling = ItemDescriptor::new(DndItemId::of("sib"), cid, 1, format!("S{i}"));
        sibling.rect = DndRect::new(10.0, 60.0, 220.0, 40.0);
        engine.register_item(sibling);
        if engine.next_tick_demand(t) == TickDemand::Idle {
            break;
        }
    }
    assert!(
        (total_dy - 1.0).abs() < 1e-3,
        "fractional remainder must survive item-only cache rebuilds, got total_dy={total_dy}"
    );
}
