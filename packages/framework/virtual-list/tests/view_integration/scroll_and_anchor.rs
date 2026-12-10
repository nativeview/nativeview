use super::*;

#[test]
fn auto_measured_viewport_and_variable_height_items_with_zero_upfront_heights() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_capture = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(400.0, 300.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 50,
            item_size_estimate: 40.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(80),
                trailing_px16: Px16::from_px_u32(40),
                max_leading_px16: Px16::from_px_u32(200),
                lookahead_secs: 0.2,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_capture.set(Some(ctrl));

        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0).flex_col())
            .child(
                VirtualList::builder()
                    .controller(ctrl)
                    .test_id("auto-list")
                    .render_item(move |idx| {
                        // Distinct natural content heights: 36, 64, 92, 120 px (NO fixed height on row wrapper!).
                        let natural_h = 36.0 + ((idx % 4) as f32) * 28.0;
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(natural_h))
                            .child(Text(format!("row {idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);

    let ctrl = ctrl_slot.get().expect("controller captured");
    let (vp_main, range, measured_0, measured_1, measured_2, measured_3) =
        h.surface.in_root_scope(|| {
            (
                untrack(|| ctrl.viewport_main().get()),
                untrack(|| ctrl.visible_range().get()),
                ctrl.item_size(0),
                ctrl.item_size(1),
                ctrl.item_size(2),
                ctrl.item_size(3),
            )
        });

    assert!(
        (vp_main - 300.0).abs() < 0.5,
        "viewport should auto-measure to 300px, got {vp_main}"
    );
    assert!(range.end >= 4, "expected >= 4 mounted items, got {range:?}");
    assert!((measured_0 - 36.0).abs() < 0.5, "row 0 height={measured_0}");
    assert!((measured_1 - 64.0).abs() < 0.5, "row 1 height={measured_1}");
    assert!((measured_2 - 92.0).abs() < 0.5, "row 2 height={measured_2}");
    assert!((measured_3 - 120.0).abs() < 0.5, "row 3 height={measured_3}");

    // Verify FlowSpacers row wrapper has NO fixed height constraint (`Auto`!).
    let row0_node = h.find("auto-list-item-0");
    let row0_layout = h
        .surface
        .store()
        .try_row::<Layout>(row0_node)
        .expect("row0 layout");
    assert!(
        row0_layout.height().is_auto(),
        "auto-measured FlowSpacers row wrapper must not force fixed height_px"
    );

    // Verify Scroll virtual hints match exact converged totals (FlowSpacers uses a real
    // leading-spacer child node, so `virtual_top_spacer` stays `None` to avoid double-subtraction).
    let scroller = h.find("auto-list");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.virtual_top_spacer(), None);
    let total_expected = h.surface.in_root_scope(|| untrack(|| ctrl.total_extent().get()));
    let virtual_total = sr.virtual_total_height().expect("virtual_total_height set");
    assert!(
        (f64::from(virtual_total) - total_expected).abs() < 1.0,
        "virtual_total_height={virtual_total} vs total_expected={total_expected}"
    );
}

#[test]
fn zero_jump_prepend_preserves_stable_item_keys_and_shifts_scroll_atomically() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let items_slot: Rc<Cell<Option<LocalSignal<Vec<u64>>>>> = Rc::new(Cell::new(None));
    let mount_counts: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let items_cap = Rc::clone(&items_slot);
    let mounts_cap = Rc::clone(&mount_counts);

    let mut h = Harness::new(400.0, 240.0, move || {
        let initial_ids: Vec<u64> = (1000..1040).collect();
        let items = LocalSignal::new(initial_ids);
        items_cap.set(Some(items));

        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 40,
            fixed_item_size: Some(48.0),
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(48),
                trailing_px16: Px16::from_px_u32(48),
                max_leading_px16: Px16::from_px_u32(96),
                lookahead_secs: 0.1,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("prepend-list")
            .get_key(move |idx| {
                items.with(|v| ItemKey::from_u64(v.get(idx).copied().unwrap_or(idx as u64)))
            })
            .render_item(move |idx| {
                let id = untrack(|| items.with(|v| v[idx]));
                mounts_cap.borrow_mut().push(id);
                Text(format!("msg-{id}")).into_any_view()
            })
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let items = items_slot.get().expect("items");

    // Scroll to offset 480px (index 10 = id 1010 at top of viewport).
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(480.0));
    h.render();

    let node_1010_before = h.find("prepend-list-item-1010");
    let mounts_1010_before = mount_counts.borrow().iter().filter(|&&id| id == 1010).count();
    assert_eq!(mounts_1010_before, 1);

    let ss_before = h
        .surface
        .store()
        .try_row::<SetSemantics>(node_1010_before)
        .expect("SetSemantics attached");
    assert_eq!(ss_before.pos_in_set(), 11); // 1-based index 10
    assert_eq!(ss_before.set_size(), 40);

    let seq_before = h.surface.in_root_scope(|| ctrl.requested_scroll_seq());

    // Prepend 15 older messages (ids 500..515).
    h.surface.in_root_scope(|| {
        items.with_mut(|v| {
            let mut next: Vec<u64> = (500..515).collect();
            next.extend_from_slice(v);
            *v = next;
        });
        ctrl.prepend(15);
    });
    h.render();

    let node_1010_after = h.find("prepend-list-item-1010");
    let mounts_1010_after = mount_counts.borrow().iter().filter(|&&id| id == 1010).count();

    // Exact same NodeId preserved (zero unmount/remount on prepend!).
    assert_eq!(node_1010_before, node_1010_after);
    assert_eq!(mounts_1010_after, 1);

    // Scroll shifted atomically by +15 * 48 = +720 -> 1200px!
    let scroller = h.find("prepend-list");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.requested_scroll_y(), Some(1200.0));
    assert!(sr.requested_scroll_seq() > seq_before);

    // SetSemantics updated reactively on the preserved node (index 10 -> 25 => pos_in_set 26, set_size 55).
    let ss_after = h
        .surface
        .store()
        .try_row::<SetSemantics>(node_1010_after)
        .expect("SetSemantics still attached");
    assert_eq!(ss_after.pos_in_set(), 26);
    assert_eq!(ss_after.set_size(), 55);
}

#[test]
fn active_fling_never_yanks_scroll_for_routine_measurements() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let item8_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h8_cap = Rc::clone(&item8_h_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let item8_h = LocalSignal::new(48.0f32);
        h8_cap.set(Some(item8_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            item_size_estimate: 48.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(144),
                trailing_px16: Px16::from_px_u32(96),
                max_leading_px16: Px16::from_px_u32(240),
                lookahead_secs: 0.1,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("fling-list")
            .render_item(move |idx| {
                Node::new()
                    .style(move || {
                        let ht = if idx == 8 { item8_h.get() } else { 48.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let item8_h = item8_h_slot.get().expect("item8_h");

    // Scroll to 480px (item 10 at top, item 8 is mounted in overscan above viewport).
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(480.0));
    h.render();
    h.pump_layout(3);

    // Enter active fling gesture and grow item 8 above the viewport from 48px -> 140px.
    let (seq_before, scroll_before) = h.surface.in_root_scope(|| {
        ctrl.set_user_scroll_state(UserScrollState::Flinging);
        (ctrl.requested_scroll_seq(), untrack(|| ctrl.scroll_offset().get()))
    });

    h.surface.in_root_scope(|| item8_h.set(140.0));
    h.render();
    h.pump_layout(3);

    let (seq_during, scroll_during, recorded_h8) = h.surface.in_root_scope(|| {
        (
            ctrl.requested_scroll_seq(),
            untrack(|| ctrl.scroll_offset().get()),
            ctrl.item_size(8),
        )
    });

    assert!(
        (recorded_h8 - 140.0).abs() < 0.5,
        "measurement must still be recorded silently: {recorded_h8}"
    );
    assert_eq!(
        seq_during, seq_before,
        "must NOT emit a scroll jump while user is flinging"
    );
    assert!(
        (scroll_during - scroll_before).abs() < 0.5,
        "scroll offset must remain untouched during fling"
    );
}

#[test]
fn scroll_past_lazy_loading_renders_placeholders_prefetch_and_preserves_averages() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let loaded_until_slot: Rc<Cell<Option<LocalSignal<usize>>>> = Rc::new(Cell::new(None));
    let needed_ranges: Rc<RefCell<Vec<Range<usize>>>> = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let loaded_cap = Rc::clone(&loaded_until_slot);
    let needed_cap = Rc::clone(&needed_ranges);

    let mut h = Harness::new(400.0, 240.0, move || {
        let loaded_until = LocalSignal::new(15usize);
        loaded_cap.set(Some(loaded_until));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 200,
            item_size_estimate: 60.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(60),
                trailing_px16: Px16::from_px_u32(60),
                max_leading_px16: Px16::from_px_u32(240),
                lookahead_secs: 0.1,
            },
            prefetch: PrefetchConfig {
                base_items: 4,
                trailing_items: 2,
                max_leading_items: 32,
                max_velocity_px_per_sec: 2000.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("lazy-list")
            .get_load_state(move |idx| {
                if idx < loaded_until.get() {
                    ItemLoadState::Ready
                } else {
                    ItemLoadState::Loading
                }
            })
            .on_range_needed(move |r| needed_cap.borrow_mut().push(r))
            .render_placeholder(move |idx| {
                // Intentionally oversized skeleton (200px) to prove it never poisons averages.
                Node::new()
                    .test_id(format!("placeholder-{idx}"))
                    .style(TypedStyle::new().width_pct(100.0).height_px(200.0))
                    .into_any_view()
            })
            .render_item(move |idx| {
                Node::new()
                    .test_id(format!("ready-{idx}"))
                    .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(3);
    let scroller = h.find("lazy-list");
    let ctrl = ctrl_slot.get().expect("ctrl");
    let loaded_until = loaded_until_slot.get().expect("loaded_until");

    // Fast forward scroll sequence into unloaded pages (index 20+).
    h.dispatch_scroll(scroller, 0.0, 400.0, 16);
    h.dispatch_scroll(scroller, 0.0, 900.0, 16);
    h.dispatch_scroll(scroller, 0.0, 1400.0, 16);
    h.pump_layout(3);

    let visible = h.surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()));
    assert!(visible.start >= 15, "scrolled into unloaded zone: {visible:?}");
    let sample_idx = visible.start;
    assert!(
        h.maybe_find(&format!("placeholder-{sample_idx}")).is_some(),
        "loading item {sample_idx} must render placeholder"
    );

    // Verify velocity-biased forward prefetch was emitted (`after > before`).
    let last_prefetch = needed_ranges.borrow().last().cloned().expect("prefetch fired");
    let lead = last_prefetch.end.saturating_sub(visible.end);
    let trail = visible.start.saturating_sub(last_prefetch.start);
    assert!(
        lead > trail,
        "forward fling prefetch must bias ahead: visible={visible:?}, prefetch={last_prefetch:?}"
    );

    // Unmeasured far item must NOT be poisoned by 200px placeholder measurements!
    let far_est = h.surface.in_root_scope(|| ctrl.item_size(190));
    assert!(
        (far_est - 60.0).abs() < 1.0,
        "placeholder measurements poisoned average: far_est={far_est}"
    );

    // Stream page in -> placeholder transitions smoothly to Ready content.
    h.surface.in_root_scope(|| loaded_until.set(100));
    h.render();
    h.pump_layout(3);
    assert!(
        h.maybe_find(&format!("ready-{sample_idx}")).is_some(),
        "loaded item {sample_idx} must swap to ready content"
    );
}

