//! Adversarial edge-case tests for the domain-neutral Scroll Minimap Rail primitive
//! (`src/minimap` and `src/view/minimap`).

use nativeview_virtual_list::{
    Axis, InlineDirection, MinimapMarkerKind, ScrubDragState, ScrubStartOutcome,
    VirtualFindMatch, VirtualFindMatches, coalesce_markers, compute_thumb_geometry,
    keyboard_step_offset, local_pointer_pos, markers_from_find_matches,
};

#[test]
fn thumb_geometry_bounds_for_zero_single_100k_tiny_and_non_finite() {
    // 0-length / NaN / negative rails -> empty finite geometry.
    for bad_rail in [0.0, -10.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let g = compute_thumb_geometry(100.0, 10_000.0, 400.0, bad_rail, 28.0);
        assert_eq!(g.size_px, 0.0);
        assert_eq!(g.offset_px, 0.0);
        assert!(!g.scrollable);
    }

    // Zero-item & single-item lists (not overflowing viewport).
    let zero = compute_thumb_geometry(0.0, 0.0, 400.0, 400.0, 28.0);
    assert!(!zero.scrollable);
    assert_eq!(zero.size_px, 400.0);
    assert_eq!(zero.offset_px, 0.0);

    let single = compute_thumb_geometry(0.0, 48.0, 400.0, 400.0, 28.0);
    assert!(!single.scrollable);
    assert_eq!(single.size_px, 400.0);

    // 100,000 items * 48px = 4,800,000px in 400px rail with min_thumb=28px.
    for scroll in [0.0, 1_200_000.0, 4_799_600.0, 9_999_999.0, f64::NAN, -50.0] {
        let g = compute_thumb_geometry(scroll, 4_800_000.0, 400.0, 400.0, 28.0);
        assert!(g.scrollable);
        assert!((g.size_px - 28.0).abs() <= 1e-4);
        assert!(g.offset_px >= 0.0 && g.offset_px + g.size_px <= 400.0 + 1e-4);
        assert!(g.offset_px.is_finite() && g.progress.is_finite());
    }

    // Tiny rail shorter than min_thumb_px must clamp thumb to rail_length (never overflow!).
    let tiny = compute_thumb_geometry(5000.0, 100_000.0, 400.0, 12.0, 28.0);
    assert_eq!(tiny.size_px, 12.0);
    assert_eq!(tiny.offset_px, 0.0);
    assert_eq!(tiny.travel_px, 0.0);
}

#[test]
fn variable_height_scrub_stays_monotonic_and_never_jumps_when_estimates_refine() {
    let mut drag = ScrubDragState::default();
    let rail = 400.0f32;
    let thumb0 = compute_thumb_geometry(0.0, 50_400.0, 400.0, rail, 40.0);
    assert!((thumb0.size_px - 40.0).abs() <= 1e-3);
    assert!((thumb0.travel_px - 360.0).abs() <= 1e-3);

    // Grab thumb at its center (y = 20.0) -> must NOT jump.
    let start = drag.begin(1, 20.0, thumb0, 0.0, 50_000.0);
    assert!(matches!(start, ScrubStartOutcome::GrabbedThumb { .. }));

    // Drag to 50% (y = 200.0 -> thumb top = 180.0, fraction = 0.5).
    let (f50, off50) = drag
        .move_to(1, 200.0, 40.0, rail, 50_000.0)
        .expect("drag move");
    assert!((f50 - 0.5).abs() <= 1e-4);
    assert!((off50 - 25_000.0).abs() <= 1.0);

    // Variable-height SizeModel refines max_scroll from 50,000 -> 80,000 while pointer stays still!
    let (f_still, off_still) = drag
        .move_to(1, 200.0, 40.0, rail, 80_000.0)
        .expect("stationary move");
    assert!((f_still - 0.5).abs() <= 1e-4);
    assert!(
        (off_still - 25_000.0).abs() <= 1e-3,
        "stationary drag must not jump when estimates refine: got {off_still}"
    );

    // Small forward drag (y = 207.2 -> fraction = 0.52) moves smoothly forward, NOT jumping to 41,600!
    let (f52, off52) = drag
        .move_to(1, 207.2, 40.0, rail, 80_000.0)
        .expect("forward step");
    assert!(f52 > 0.51 && f52 < 0.53);
    assert!(
        off52 > off_still && off52 < 28_000.0,
        "expected smooth monotonic increment, got {off52}"
    );

    // Drag all the way to bottom (y = 380.0 -> fraction = 1.0) reaches exact refined max_scroll (80,000)!
    let (f100, off100) = drag
        .move_to(1, 380.0, 40.0, rail, 80_000.0)
        .expect("bottom");
    assert!((f100 - 1.0).abs() <= 1e-4);
    assert!((off100 - 80_000.0).abs() <= 1.0);

    // Drag all the way back to top (y = 20.0 -> fraction = 0.0) reaches exact 0.0!
    let (f0, off0) = drag.move_to(1, 20.0, 40.0, rail, 80_000.0).expect("top");
    assert!(f0.abs() <= 1e-4);
    assert!(off0.abs() <= 1e-3);

    // Non-finite pointer coords ignored cleanly without corrupting state.
    assert!(drag.move_to(1, f32::NAN, 40.0, rail, 80_000.0).is_none());
    assert!(drag.move_to(99, 100.0, 40.0, rail, 80_000.0).is_none());
}

#[test]
fn scrub_drag_locks_thumb_size_when_live_thumb_shrinks_mid_drag() {
    let mut drag = ScrubDragState::default();
    let rail = 400.0f32;
    // Initial thumb is large (120px on 400px rail -> travel = 280px).
    let thumb0 = compute_thumb_geometry(0.0, 1_333.33, 400.0, rail, 28.0);
    assert!((thumb0.size_px - 120.0).abs() <= 0.5);

    // Grab thumb near its bottom edge (y = 100.0, grab_offset = 100.0).
    let start = drag.begin(1, 100.0, thumb0, 0.0, 1_000.0);
    assert!(matches!(start, ScrubStartOutcome::GrabbedThumb { .. }));
    assert!((drag.locked_thumb_size_px().expect("locked") - thumb0.size_px).abs() <= 1e-3);

    // Move to y = 240.0 (50% of 280px travel).
    let (f50, off50) = drag
        .move_to(1, 240.0, thumb0.size_px, rail, 1_000.0)
        .expect("mid");
    assert!((f50 - 0.5).abs() <= 1e-3);

    // Mid-drag, measured rows cause total_extent to explode so live thumb shrinks from 120px -> 28px!
    // Holding pointer stationary at y = 240.0 MUST cause 0 jump!
    let (f_hold, off_hold) = drag
        .move_to(1, 240.0, 28.0, rail, 50_000.0)
        .expect("stationary hold");
    assert!((f_hold - f50).abs() <= 1e-4, "stationary hold jumped fraction: {f50} -> {f_hold}");
    assert!((off_hold - off50).abs() <= 1e-3, "stationary hold jumped offset: {off50} -> {off_hold}");

    // Dragging to rail bottom (y = 380.0 = 280 + 100) MUST reach exact fraction = 1.0 and 50_000.0!
    let (f_end, off_end) = drag
        .move_to(1, 380.0, 28.0, rail, 50_000.0)
        .expect("bottom");
    assert!((f_end - 1.0).abs() <= 1e-4, "bottom must be reachable, got fraction={f_end}");
    assert!((off_end - 50_000.0).abs() <= 1.0, "expected 50_000.0, got {off_end}");

    // Cancelling releases the locked thumb size.
    drag.cancel();
    assert!(drag.locked_thumb_size_px().is_none());
}

#[test]
fn marker_coalescing_bounds_count_and_preserves_active_find_match() {
    let raw_matches: Vec<VirtualFindMatch> = (0..5_000)
        .map(|i| VirtualFindMatch {
            item_index: i * 2,
            byte_range: 0..3,
            occurrence_in_item: 0,
        })
        .collect();
    let matches = VirtualFindMatches::from_slice(&raw_matches);
    let markers = markers_from_find_matches(&matches, Some(2_500), 10_000, |idx| {
        Some((idx as f32) / 10_000.0)
    });
    assert_eq!(markers.len(), 5_000);

    let coalesced = coalesce_markers(&markers, 400.0, 2.0, 128, 10_000, |_| None);
    assert!(coalesced.len() <= 128);
    let total_density: u32 = coalesced.iter().map(|m| m.density).sum();
    assert_eq!(total_density, 5_000);
    assert!(
        coalesced
            .iter()
            .any(|m| m.kind == MinimapMarkerKind::ActiveFindMatch),
        "ActiveFindMatch must survive coalescing at top priority"
    );
    for m in &coalesced {
        assert!(m.offset_px >= 0.0 && m.offset_px + m.size_px <= 400.0 + 1e-3);
    }

    // Horizontal RTL coordinate inversion and keyboard RTL stepping check.
    let (rtl_pos, rtl_len) = local_pointer_pos(
        10.0,
        5.0,
        None,
        None,
        Some((0.0, 0.0, 400.0, 16.0)),
        Axis::Horizontal,
        InlineDirection::Rtl,
        400.0,
    )
    .expect("rtl pos");
    assert_eq!(rtl_len, 400.0);
    assert!((rtl_pos - 390.0).abs() <= 1e-3);

    let rtl_left = keyboard_step_offset(
        "ArrowLeft",
        500.0,
        5_000.0,
        400.0,
        Axis::Horizontal,
        InlineDirection::Rtl,
        0.15,
        0.90,
    )
    .expect("rtl left");
    assert!(rtl_left > 500.0, "ArrowLeft advances in horizontal RTL");
    let rtl_right = keyboard_step_offset(
        "ArrowRight",
        500.0,
        5_000.0,
        400.0,
        Axis::Horizontal,
        InlineDirection::Rtl,
        0.15,
        0.90,
    )
    .expect("rtl right");
    assert!(rtl_right < 500.0, "ArrowRight retreats in horizontal RTL");
}

#[cfg(feature = "view")]
mod headless_view_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_MOUSE,
        NodeId, PointerEventInput, ScrollEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{
        Accessibility, AriaOrientation, AriaRelations, AriaRole, Interaction, Layout, Position,
        Visual,
    };
    use nativeview_test_support::text::{TextScope, subtree_text};
    use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Show, Text, View};
    use nativeview_virtual_list::{
        Axis, InlineDirection, MinimapConfig, MinimapMarker, MinimapMarkerKind, MinimapPlacement,
        MinimapPreview, OverscanConfig, Px16, ResolvedMinimapMarker, RowContent, ScrollAlign,
        ScrollMinimap, UserScrollState, VirtualFindController, VirtualFindOptions,
        VirtualFindQuery, VirtualList, VirtualListController, VirtualListControllerConfig,
    };

    const NO_OVERSCAN: OverscanConfig = OverscanConfig {
        base_px16: Px16::ZERO,
        trailing_px16: Px16::ZERO,
        max_leading_px16: Px16::ZERO,
        lookahead_secs: 0.0,
    };

    struct Harness {
        surface: ReactiveSurface,
        backend: HeadlessBackend,
        frame_id: FrameId,
        ts_us: u64,
        layout_buf: EventBatchBuf,
    }

    impl Harness {
        fn new<V: View + 'static>(
            width: f32,
            height: f32,
            root: impl FnOnce() -> V + 'static,
        ) -> Self {
            let mut backend = HeadlessBackend::new();
            backend.set_viewport(
                SurfaceId::ROOT,
                Viewport {
                    width,
                    height,
                    scale_factor: 1.0,
                },
            );
            let mut h = Self {
                surface: ReactiveSurface::new(SurfaceId::ROOT, root),
                backend,
                frame_id: FrameId::ZERO,
                ts_us: 16_000,
                layout_buf: EventBatchBuf::new(),
            };
            h.render();
            h.pump_layout(4);
            h
        }

        fn render(&mut self) {
            self.frame_id = self.frame_id.next();
            self.surface
                .commit_to(self.frame_id, &mut self.backend)
                .expect("commit_to succeeded");
        }

        fn pump_layout(&mut self, max_passes: usize) {
            for _ in 0..max_passes {
                self.ts_us += 16_000;
                self.layout_buf.clear();
                let pushed = self.backend.scene_mut().push_changed_layout_events(
                    self.surface.store(),
                    self.surface.last_changes(),
                    SurfaceId::ROOT,
                    TimestampUs(self.ts_us),
                    &mut self.layout_buf,
                );
                if pushed == 0 {
                    break;
                }
                let dirty = self.surface.dispatch_events(self.layout_buf.as_validated());
                if dirty || self.surface.has_dirty_work() {
                    self.render();
                } else {
                    break;
                }
            }
        }

        fn tick_ms(&mut self, dt_ms: u64) {
            self.ts_us += dt_ms * 1_000;
            let _ = self.surface.tick(self.ts_us / 1_000);
            self.render();
        }

        fn dispatch_pointer(
            &mut self,
            node: NodeId,
            event: InteractionEvent,
            x: f32,
            y: f32,
            pointer_id: u32,
        ) {
            self.dispatch_pointer_ex(node, event, x, y, pointer_id, true, EventFlags::EMPTY);
        }

        #[allow(clippy::too_many_arguments)]
        fn dispatch_pointer_ex(
            &mut self,
            node: NodeId,
            event: InteractionEvent,
            x: f32,
            y: f32,
            pointer_id: u32,
            primary: bool,
            flags: EventFlags,
        ) {
            self.ts_us += 16_000;
            let mut buf = EventBatchBuf::new();
            buf.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(self.ts_us),
                event,
                x,
                y,
                pointer_id,
                buttons: if matches!(
                    event,
                    InteractionEvent::PointerDown | InteractionEvent::PointerMove
                ) {
                    1
                } else {
                    0
                },
                pointer_type: NV_POINTER_TYPE_MOUSE,
                primary,
                flags,
                norm: None,
            });
            let _ = self.surface.dispatch_events(buf.as_validated());
            self.render();
        }

        fn dispatch_scroll(&mut self, node: NodeId, x: f32, y: f32, content_height: f32) {
            self.ts_us += 16_000;
            let mut buf = EventBatchBuf::new();
            buf.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(self.ts_us),
                x,
                y,
                content_width: 400.0,
                content_height,
            });
            let _ = self.surface.dispatch_events(buf.as_validated());
            self.render();
        }

        fn dispatch_key(&mut self, node: NodeId, key: &str) {
            self.dispatch_key_ex(node, key, 0, EventFlags::EMPTY);
        }

        fn dispatch_key_ex(&mut self, node: NodeId, key: &str, key_code: u32, flags: EventFlags) {
            self.ts_us += 16_000;
            let mut buf = EventBatchBuf::new();
            buf.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(self.ts_us),
                key_code,
                key,
                code: key,
                flags,
            });
            let _ = self.surface.dispatch_events(buf.as_validated());
            self.render();
        }

        fn dispatch_focus_blur(&mut self, node: NodeId, event: InteractionEvent) {
            self.ts_us += 16_000;
            let mut buf = EventBatchBuf::new();
            match event {
                InteractionEvent::Focus => {
                    buf.push_focus(SurfaceId::ROOT, node, TimestampUs(self.ts_us));
                }
                InteractionEvent::Blur => {
                    buf.push_blur(SurfaceId::ROOT, node, TimestampUs(self.ts_us));
                }
                _ => {}
            }
            let _ = self.surface.dispatch_events(buf.as_validated());
            self.render();
        }

        fn find(&self, tid: &str) -> NodeId {
            let found = self.surface.store().find_by_test_id(tid);
            assert!(found.is_some(), "missing test_id '{tid}'");
            found.expect("test_id verified present")
        }
    }

    #[test]
    fn minimap_zero_single_100k_drag_click_cancel_and_aria() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let previews: Rc<RefCell<Vec<Option<MinimapPreview>>>> = Rc::default();
        let (lc, pv) = (Rc::clone(&list_slot), Rc::clone(&previews));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100_000,
                fixed_item_size: Some(48.0),
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            let section_markers: Arc<[MinimapMarker]> = Arc::from([
                MinimapMarker::at_fraction(0.0, MinimapMarkerKind::Section)
                    .with_label("Intro"),
                MinimapMarker::at_fraction(0.5, MinimapMarkerKind::Section)
                    .with_label("Middle Chapter"),
                MinimapMarker::at_fraction(0.9, MinimapMarkerKind::Section)
                    .with_label("Appendix"),
            ]);
            let cfg = MinimapConfig {
                aria_label: "Document overview".to_owned(),
                controls_id: Some("doc-list".to_owned()),
                min_thumb_px: 28.0,
                ..MinimapConfig::default()
            };
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .test_id("doc-list")
                        .render_item(|idx: usize| Text(format!("Line {idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .config(cfg)
                        .markers(section_markers)
                        .rail_length_override(400.0)
                        .test_id("minimap")
                        .on_preview(move |p| pv.borrow_mut().push(p))
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let rail = h.find("minimap");
        let thumb = h.find("minimap-thumb");

        // 1. Verify 100k thumb clamped to min_thumb_px=28.0 and full ARIA attributes.
        let thumb_layout = h.surface.store().row::<Layout>(thumb);
        assert!((thumb_layout.height().value() - 28.0).abs() <= 0.5);
        assert!((thumb_layout.inset_top().value() - 0.0).abs() <= 0.5);

        let a11y = h.surface.store().row::<Accessibility>(rail);
        assert_eq!(a11y.role(), Some(AriaRole::Slider));
        assert_eq!(a11y.orientation(), Some(AriaOrientation::Vertical));
        assert_eq!(a11y.label(), "Document overview");
        assert_eq!(a11y.value_min(), Some(0.0));
        assert_eq!(a11y.value_max(), Some(100.0));
        assert_eq!(a11y.value_now(), Some(0.0));
        assert!(a11y.value_text().contains("Intro"), "got {}", a11y.value_text());
        let rel = h
            .surface
            .store()
            .resource::<AriaRelations>(a11y.relations())
            .expect("aria relations");
        assert_eq!(rel.controls(), "doc-list");
        assert_eq!(h.surface.store().row::<Interaction>(rail).tab_index(), Some(0));

        // 2. Hover preview + PointerLeave clears preview.
        h.dispatch_pointer(rail, InteractionEvent::PointerMove, 390.0, 210.0, 1);
        assert_eq!(
            previews
                .borrow()
                .last()
                .and_then(|o| o.as_ref())
                .and_then(|p| p.marker.as_ref())
                .and_then(|m| m.label.as_deref()),
            Some("Middle Chapter")
        );
        h.dispatch_pointer(rail, InteractionEvent::PointerLeave, 390.0, 210.0, 1);
        assert!(previews.borrow().last().is_some_and(Option::is_none));

        // 3. Click track at y=200 (middle of 400px rail) -> jumps immediately to ~50% of 4,799,600!
        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 200.0, 1);
        let after_click = h.surface.in_root_scope(|| list.scroll_offset().get());
        let max_scroll = 100_000.0 * 48.0 - 400.0;
        assert!(
            (after_click - max_scroll * 0.5).abs() < 2_000.0,
            "expected click at midpoint ~{}, got {after_click}",
            max_scroll * 0.5
        );
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing
        );

        // 4. Drag down to bottom (including out-of-bounds y=9999) -> clamps cleanly to max_scroll.
        h.dispatch_pointer(rail, InteractionEvent::PointerMove, 390.0, 9999.0, 1);
        let at_end = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!((at_end - max_scroll).abs() <= 2.0);
        let thumb_end = h.surface.store().row::<Layout>(thumb);
        assert!(
            (thumb_end.inset_top().value() - 372.0).abs() <= 1.0,
            "thumb must sit cleanly at 400-28=372 without overflow"
        );
        assert_eq!(h.surface.store().row::<Accessibility>(rail).value_now(), Some(100.0));

        // 5. PointerCancel exits scrub cleanly and restores UserScrollState::Idle.
        h.dispatch_pointer(rail, InteractionEvent::PointerCancel, 390.0, 400.0, 1);
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Idle
        );

        // 6. Focus / Blur preview + Keyboard stepping (Home, ArrowDown, PageDown, End, PageUp, ArrowUp).
        h.dispatch_focus_blur(rail, InteractionEvent::Focus);
        assert!(previews.borrow().last().is_some_and(Option::is_some));
        h.dispatch_key(rail, "Home");
        assert_eq!(h.surface.in_root_scope(|| list.scroll_offset().get()), 0.0);
        h.dispatch_key(rail, "ArrowDown");
        let after_arrow = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!((after_arrow - 60.0).abs() <= 1.0, "expected 0.15*400=60px, got {after_arrow}");
        h.dispatch_key(rail, "PageDown");
        let after_page = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!((after_page - 420.0).abs() <= 1.0, "expected 60+360=420px, got {after_page}");
        h.dispatch_key(rail, "End");
        assert!((h.surface.in_root_scope(|| list.scroll_offset().get()) - max_scroll).abs() <= 2.0);
        h.dispatch_key(rail, "PageUp");
        assert!(h.surface.in_root_scope(|| list.scroll_offset().get()) < max_scroll);
        h.dispatch_focus_blur(rail, InteractionEvent::Blur);
        assert!(previews.borrow().last().is_some_and(Option::is_none));

        // 7. Shrink list to 1 item and 0 items -> thumb expands to full rail (400px), zero NaN!
        h.surface.in_root_scope(|| list.set_count(1));
        h.render();
        assert!((h.surface.store().row::<Layout>(thumb).height().value() - 400.0).abs() <= 1.0);
        h.surface.in_root_scope(|| list.set_count(0));
        h.render();
        assert!((h.surface.store().row::<Layout>(thumb).height().value() - 400.0).abs() <= 1.0);
    }

    #[test]
    fn variable_height_sizetree_scrub_and_find_marker_sync_and_rtl() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                item_size_estimate: 40.0,
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 10 || idx == 250 || idx == 490 {
                    std::borrow::Cow::Borrowed("sync-match")
                } else {
                    std::borrow::Cow::Borrowed("plain")
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));

            let cfg = MinimapConfig {
                direction: InlineDirection::Rtl,
                placement: MinimapPlacement::InlineEnd,
                min_thumb_px: 28.0,
                ..MinimapConfig::default()
            };

            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| {
                            // Rows 200..300 are 3x taller (120px vs 40px estimate)!
                            let h_px = if (200..300).contains(&idx) { 120.0 } else { 40.0 };
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(h_px))
                                .child(Text(format!("var {idx}")))
                                .into_any_view()
                        })
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .find(find)
                        .config(cfg)
                        .rail_length_override(400.0)
                        .test_id("rtl-minimap")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");
        let rail = h.find("rtl-minimap");

        // 1. RTL InlineEnd places vertical rail explicitly at inset_left = 0.0 (and inset_right auto).
        let rail_layout = h.surface.store().row::<Layout>(rail);
        assert!(
            !rail_layout.inset_left().is_auto()
                && rail_layout.inset_right().is_auto()
                && (rail_layout.inset_left().value() - 0.0).abs() <= 0.5,
            "RTL InlineEnd must explicitly set inset_left=0 and leave inset_right=auto (left={:?}, right={:?})",
            rail_layout.inset_left(),
            rail_layout.inset_right()
        );

        // 2. Find-match marker sync: searching lights up marker nodes on the rail!
        let marker_count_before = h.surface.store().children(rail).len();
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "sync-match",
                VirtualFindOptions::default().chunk_size(0),
            ));
        });
        h.render();
        let marker_count_after = h.surface.store().children(rail).len();
        assert!(
            marker_count_after >= marker_count_before + 3,
            "expected 3 find match markers added to minimap (before={marker_count_before}, after={marker_count_after})"
        );

        // 3. Variable-height scrub: drag to midpoint where 120px rows live, pump layout so SizeModel
        //    refines total_extent mid-drag -> scroll_offset must NOT jump!
        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 8.0, 200.0, 1);
        let offset_before_measure = h.surface.in_root_scope(|| list.scroll_offset().get());
        let total_before = h.surface.in_root_scope(|| list.total_extent().get());
        h.pump_layout(4);
        let offset_after_measure = h.surface.in_root_scope(|| list.scroll_offset().get());
        let total_after = h.surface.in_root_scope(|| list.total_extent().get());
        assert!(
            total_after > total_before,
            "tall rows should have refined total_extent ({total_before} -> {total_after})"
        );
        assert!(
            (offset_after_measure - offset_before_measure).abs() <= 1.0,
            "mid-scrub estimate refinement must not yank scroll_offset ({offset_before_measure} -> {offset_after_measure})"
        );

        // Finish drag to bottom -> reaches the NEW refined max_scroll cleanly!
        h.dispatch_pointer(rail, InteractionEvent::PointerMove, 8.0, 400.0, 1);
        h.dispatch_pointer(rail, InteractionEvent::PointerUp, 8.0, 400.0, 1);
        let final_off = h.surface.in_root_scope(|| list.scroll_offset().get());
        let final_max = h.surface.in_root_scope(|| list.total_extent().get()) - 400.0;
        assert!((final_off - final_max).abs() <= 5.0);
    }

    #[test]
    fn smooth_jump_respects_reduced_motion() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc = Rc::clone(&list_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            let cfg = MinimapConfig {
                smooth_jump: true,
                ..MinimapConfig::default()
            };
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("s{idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .config(cfg)
                        .rail_length_override(400.0)
                        .reduced_motion_override(false)
                        .test_id("smooth-rail")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let rail = h.find("smooth-rail");
        // Click near bottom (y=360) and release immediately.
        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 360.0, 1);
        h.dispatch_pointer(rail, InteractionEvent::PointerUp, 390.0, 360.0, 1);
        h.tick_ms(16);
        h.tick_ms(50);
        let mid = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(mid > 0.0 && mid < 3600.0, "expected smooth intermediate offset, got {mid}");
        for _ in 0..8 {
            h.tick_ms(40);
        }
        let end = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(end > 3000.0, "expected smooth jump to settle near bottom, got {end}");

        // With reduced_motion_override(true), click-to-jump snaps immediately in 0 ticks.
        let list2_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc2 = Rc::clone(&list2_slot);
        let mut h2 = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc2.set(Some(list));
            let cfg = MinimapConfig {
                smooth_jump: true,
                ..MinimapConfig::default()
            };
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("s{idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .config(cfg)
                        .rail_length_override(400.0)
                        .reduced_motion_override(true)
                        .test_id("reduced-rail")
                        .build(),
                )
        });
        let list2 = list2_slot.get().expect("list2");
        let rail2 = h2.find("reduced-rail");
        h2.dispatch_pointer(rail2, InteractionEvent::PointerDown, 390.0, 360.0, 1);
        h2.dispatch_pointer(rail2, InteractionEvent::PointerUp, 390.0, 360.0, 1);
        let snapped = h2.surface.in_root_scope(|| list2.scroll_offset().get());
        assert!(snapped > 3000.0, "reduced motion must jump instantaneously in 0 ticks, got {snapped}");
    }

    #[test]
    fn unmount_mid_drag_resets_scrubbing_and_disposed_scope_safe() {
        let show_rail_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
        let show_list_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let previews: Rc<RefCell<Vec<Option<MinimapPreview>>>> = Rc::default();
        let (sr, sl, lc, pv) = (
            Rc::clone(&show_rail_slot),
            Rc::clone(&show_list_slot),
            Rc::clone(&list_slot),
            Rc::clone(&previews),
        );

        let mut h = Harness::new(400.0, 400.0, move || {
            let show_rail = LocalSignal::new(true);
            let show_list = LocalSignal::new(true);
            sr.set(Some(show_rail));
            sl.set(Some(show_list));
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("u{idx}")).into_any_view())
                        .build(),
                )
                .child(Show::new(
                    move || show_rail.get(),
                    move || {
                        let pv_cb = Rc::clone(&pv);
                        ScrollMinimap::builder()
                            .controller(list)
                            .rail_length_override(400.0)
                            .test_id("unmount-rail")
                            .on_preview(move |p| pv_cb.borrow_mut().push(p))
                            .build()
                            .into_any_view()
                    },
                ))
                .child(Show::new(
                    move || show_list.get(),
                    move || {
                        let temp = VirtualListController::with_count(20);
                        ScrollMinimap::builder()
                            .controller(temp)
                            .rail_length_override(200.0)
                            .build()
                            .into_any_view()
                    },
                ))
        });

        let show_rail = show_rail_slot.get().expect("show_rail");
        let show_list = show_list_slot.get().expect("show_list");
        let list = list_slot.get().expect("list");
        let rail = h.find("unmount-rail");

        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 200.0, 1);
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing
        );
        assert!(previews.borrow().last().is_some_and(Option::is_some));

        // Unmount minimap mid-drag -> must release Scrubbing -> Idle and notify on_preview(None).
        h.surface.in_root_scope(|| show_rail.set(false));
        h.render();
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Idle
        );
        assert!(
            previews.borrow().last().is_some_and(Option::is_none),
            "unmount mid-drag must clear active preview"
        );

        // Unmounting a nested controller+minimap scope must also dispose cleanly without panics.
        h.surface.in_root_scope(|| show_list.set(false));
        h.render();
    }

    #[test]
    fn host_scroll_echo_and_settled_do_not_break_scrubbing() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc = Rc::clone(&list_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .test_id("scrub-list")
                        .render_item(|idx: usize| Text(format!("r{idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .rail_length_override(400.0)
                        .test_id("scrub-rail")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let list_node = h.find("scrub-list");
        let rail = h.find("scrub-rail");

        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 200.0, 1);
        let scrubbed_off = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(scrubbed_off > 5_000.0);
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing
        );

        // Stale/lagged host ScrollEvent (y = 120.0) + echo of scrubbed offset + tick past settled debounce.
        h.dispatch_scroll(list_node, 0.0, 120.0, 20_000.0);
        h.dispatch_scroll(list_node, 0.0, scrubbed_off as f32, 20_000.0);
        for _ in 0..8 {
            h.tick_ms(40);
        }
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing,
            "host scroll echo & settled timer must not drop Scrubbing mid-drag"
        );
        let after_off = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(
            (after_off - scrubbed_off).abs() <= 1.0,
            "stale host scroll must not rewind offset during scrub ({scrubbed_off} -> {after_off})"
        );
    }

    #[test]
    fn multitouch_and_secondary_button_do_not_hijack_or_abort_drag() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc = Rc::clone(&list_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 500,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("m{idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .rail_length_override(400.0)
                        .test_id("mt-rail")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let rail = h.find("mt-rail");

        // Primary drag starts at midpoint (pointer_id = 1).
        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 200.0, 1);
        let off_mid = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing
        );

        // Second finger PointerDown (primary=false, pointer_id=2) & PointerMove near top -> ignored!
        h.dispatch_pointer_ex(
            rail,
            InteractionEvent::PointerDown,
            390.0,
            10.0,
            2,
            false,
            EventFlags::EMPTY,
        );
        h.dispatch_pointer_ex(
            rail,
            InteractionEvent::PointerMove,
            390.0,
            10.0,
            2,
            false,
            EventFlags::EMPTY,
        );
        // Right-button PointerUp on same pointer_id=1 -> ignored!
        h.dispatch_pointer_ex(
            rail,
            InteractionEvent::PointerUp,
            390.0,
            200.0,
            1,
            true,
            EventFlags::EMPTY.with_pointer_button(2),
        );
        // Second finger PointerUp (pointer_id=2) -> ignored!
        h.dispatch_pointer_ex(
            rail,
            InteractionEvent::PointerUp,
            390.0,
            10.0,
            2,
            false,
            EventFlags::EMPTY,
        );

        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Scrubbing,
            "secondary finger/button must not abort active primary drag"
        );
        assert!((h.surface.in_root_scope(|| list.scroll_offset().get()) - off_mid).abs() <= 1.0);

        // Primary pointer 1 can still drag smoothly to bottom!
        h.dispatch_pointer(rail, InteractionEvent::PointerMove, 390.0, 390.0, 1);
        assert!(h.surface.in_root_scope(|| list.scroll_offset().get()) > off_mid + 5_000.0);
        h.dispatch_pointer(rail, InteractionEvent::PointerUp, 390.0, 390.0, 1);
        assert_eq!(
            h.surface.in_root_scope(|| list.user_scroll_state()),
            UserScrollState::Idle
        );
    }

    #[test]
    fn smooth_jump_overrides_flinging_and_does_not_pin_thumb_early() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc = Rc::clone(&list_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            let cfg = MinimapConfig {
                smooth_jump: true,
                ..MinimapConfig::default()
            };
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| Text(format!("f{idx}")).into_any_view())
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .config(cfg)
                        .rail_length_override(400.0)
                        .reduced_motion_override(false)
                        .test_id("fling-smooth")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let rail = h.find("fling-smooth");
        let thumb = h.find("fling-smooth-thumb");

        h.surface
            .in_root_scope(|| list.set_user_scroll_state(UserScrollState::Flinging));
        h.dispatch_pointer(rail, InteractionEvent::PointerDown, 390.0, 360.0, 1);
        // Before any frame tick, thumb must NOT teleport to bottom (smooth jump eases from 0).
        let thumb_y0 = h.surface.store().row::<Layout>(thumb).inset_top().value();
        assert!(
            thumb_y0 < 10.0,
            "smooth track jump must not pin thumb to target before easing, got y={thumb_y0}"
        );
        h.dispatch_pointer(rail, InteractionEvent::PointerUp, 390.0, 360.0, 1);
        h.tick_ms(16);
        h.tick_ms(50);
        let mid = h.surface.in_root_scope(|| list.scroll_offset().get());
        assert!(mid > 0.0 && mid < 3600.0, "expected smooth progress after Flinging, got {mid}");
        for _ in 0..8 {
            h.tick_ms(40);
        }
        assert!(h.surface.in_root_scope(|| list.scroll_offset().get()) > 3000.0);
    }

    #[test]
    fn minimap_ignores_modified_keys_and_ime_events() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let lc = Rc::clone(&list_slot);

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 100,
                fixed_item_size: Some(40.0),
                ..VirtualListControllerConfig::default()
            });
            lc.set(Some(list));
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .rail_length_override(400.0)
                        .test_id("key-rail")
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let rail = h.find("key-rail");

        h.dispatch_key_ex(rail, "ArrowDown", 0, EventFlags::MOD_META);
        h.dispatch_key_ex(rail, "ArrowDown", 0, EventFlags::MOD_CTRL);
        h.dispatch_key_ex(rail, "End", 0, EventFlags::MOD_ALT);
        h.dispatch_key_ex(rail, "PageDown", 229, EventFlags::EMPTY);
        h.dispatch_key_ex(rail, "Process", 0, EventFlags::EMPTY);
        h.dispatch_key_ex(rail, "Dead", 0, EventFlags::EMPTY);
        assert_eq!(h.surface.in_root_scope(|| list.scroll_offset().get()), 0.0);
    }

    #[test]
    fn variable_height_updates_markers_and_custom_render_marker_reacts() {
        let list_slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
        let find_slot: Rc<Cell<Option<VirtualFindController>>> = Rc::default();
        let (lc, fc) = (Rc::clone(&list_slot), Rc::clone(&find_slot));

        let mut h = Harness::new(400.0, 400.0, move || {
            let list = VirtualListController::new(VirtualListControllerConfig {
                item_count: 40,
                item_size_estimate: 40.0,
                overscan: NO_OVERSCAN,
                row_content: RowContent::Exact,
                ..VirtualListControllerConfig::default()
            });
            let find = VirtualFindController::with_extractor(list, |idx| {
                if idx == 5 || idx == 35 {
                    std::borrow::Cow::Borrowed("marker-hit")
                } else {
                    std::borrow::Cow::Borrowed("plain")
                }
            });
            find.set_reduced_motion_override(Some(true));
            lc.set(Some(list));
            fc.set(Some(find));
            let static_markers: Arc<[MinimapMarker]> =
                Arc::from([MinimapMarker::at_index(20, MinimapMarkerKind::Section).with_label("Mid")]);

            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(400.0),
                )
                .child(
                    VirtualList::builder()
                        .controller(list)
                        .viewport_override(400.0)
                        .render_item(|idx: usize| {
                            // Rows 0..10 measure 40px on initial mount; rows 20..30 are 6x taller
                            // (240px) so scrolling into them shifts `total_extent` non-uniformly.
                            let h_px = if (20..30).contains(&idx) { 240.0 } else { 40.0 };
                            Node::new()
                                .style(TypedStyle::new().width_pct(100.0).height_px(h_px))
                                .child(Text(format!("row {idx}")))
                                .into_any_view()
                        })
                        .build(),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .find(find)
                        .markers(static_markers)
                        .rail_length_override(400.0)
                        .test_id("custom-rail")
                        .render_marker(|m: ResolvedMinimapMarker| {
                            Text(format!("{:?}:{}", m.kind, m.density)).into_any_view()
                        })
                        .build(),
                )
        });

        let list = list_slot.get().expect("list");
        let find = find_slot.get().expect("find");
        let rail = h.find("custom-rail");

        // Trigger search -> item 5 is ActiveFindMatch, item 35 is FindMatch.
        h.surface.in_root_scope(|| {
            find.set_query(VirtualFindQuery::with_options(
                "marker-hit",
                VirtualFindOptions::default().chunk_size(0),
            ));
        });
        h.render();

        let collect_markers = |h: &Harness| -> Vec<(String, f32, Option<i32>)> {
            h.surface
                .store()
                .children(rail)
                .iter()
                .filter_map(|&cid| {
                    let text = subtree_text(h.surface.store(), cid, TextScope::All);
                    if text.is_empty() {
                        return None;
                    }
                    let top = h.surface.store().row::<Layout>(cid).inset_top().value();
                    let z = h.surface.store().row::<Visual>(cid).z_index();
                    Some((text, top, z))
                })
                .collect()
        };

        let before_nav = collect_markers(&h);
        assert!(
            before_nav
                .iter()
                .any(|(t, _, z)| t == "ActiveFindMatch:1" && *z == Some(3)),
            "expected ActiveFindMatch custom marker with z_index=3, got {before_nav:?}"
        );
        assert!(
            before_nav
                .iter()
                .any(|(t, _, z)| t == "FindMatch:1" && *z == Some(1)),
            "expected FindMatch custom marker with z_index=1, got {before_nav:?}"
        );

        // Remember bottom marker's top offset before switching active match from row 5 -> row 35.
        let (_, bottom_top_before, _) = before_nav
            .iter()
            .find(|(t, _, _)| t == "FindMatch:1")
            .cloned()
            .expect("bottom FindMatch");

        // Advance active match to row 35 -> existing bucket MUST upgrade custom text to
        // `ActiveFindMatch:1` AND wrapper `Visual::z_index` to `Some(3)`!
        h.surface.in_root_scope(|| {
            let _ = find.next_match();
        });
        h.render();
        let after_nav = collect_markers(&h);
        let active_now = after_nav
            .iter()
            .find(|(t, _, _)| t == "ActiveFindMatch:1")
            .cloned()
            .expect("upgraded ActiveFindMatch");
        assert_eq!(active_now.2, Some(3));
        assert!(
            (active_now.1 - bottom_top_before).abs() <= 5.0,
            "active marker should now be on the bottom bucket ({} vs {})",
            active_now.1,
            bottom_top_before
        );

        // Growing total_extent via non-uniform measured item heights (rows 20..30 = 240px while
        // rows 0..10 remain 40px) must reposition the ItemIndex(20) Section marker!
        let section_before = after_nav
            .iter()
            .find(|(t, _, _)| t == "Section:1")
            .expect("Section marker")
            .1;
        let total_before = h.surface.in_root_scope(|| list.total_extent().get());
        h.surface.in_root_scope(|| {
            list.scroll_to_index(22, ScrollAlign::Start);
        });
        h.render();
        h.pump_layout(4);
        let total_after = h.surface.in_root_scope(|| list.total_extent().get());
        assert!(
            total_after > total_before + 200.0,
            "scrolling to 240px rows must grow total_extent ({total_before} -> {total_after})"
        );
        let section_measured = collect_markers(&h)
            .into_iter()
            .find(|(t, _, _)| t == "Section:1")
            .expect("Section measured")
            .1;
        assert!(
            (section_measured - section_before).abs() > 15.0,
            "variable-height measurement must reposition ItemIndex marker (before={section_before}, measured={section_measured}, total {total_before} -> {total_after})"
        );
    }

    #[test]
    fn horizontal_rtl_explicit_length_anchors_inset_right() {
        let h = Harness::new(400.0, 200.0, || {
            let list = VirtualListController::with_count(100);
            let cfg = MinimapConfig {
                axis: Axis::Horizontal,
                direction: InlineDirection::Rtl,
                placement: MinimapPlacement::InlineEnd,
                ..MinimapConfig::default()
            };
            Node::new()
                .style(
                    TypedStyle::new()
                        .position(Position::Relative)
                        .width_px(400.0)
                        .height_px(200.0),
                )
                .child(
                    ScrollMinimap::builder()
                        .controller(list)
                        .config(cfg)
                        .rail_length_override(200.0)
                        .test_id("horiz-rtl-rail")
                        .build(),
                )
        });
        let rail = h.find("horiz-rtl-rail");
        let layout = h.surface.store().row::<Layout>(rail);
        assert!(
            !layout.inset_right().is_auto()
                && layout.inset_left().is_auto()
                && (layout.inset_right().value() - 0.0).abs() <= 0.5,
            "horizontal RTL with explicit rail_length_override must anchor inset_right=0 (left={:?}, right={:?})",
            layout.inset_left(),
            layout.inset_right()
        );
    }
}
