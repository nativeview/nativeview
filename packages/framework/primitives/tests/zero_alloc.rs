//! Zero-allocation steady-state guards and compound primitive integration tests.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{HostToolkit, PlatformOs, SizeClass, TraitEnvironment};
use nativeview_primitives::{
    choice_nav_index, choice_nav_index_any_axis, choice_tab_stop, combobox, dialog, dropzone,
    field, number_field, pin_input, popover, select, switch, tabs, tag_input, toast,
    CorridorConfig, CorridorDecision, FocusableEntry, HoverCorridor, Orientation, PointerSample,
    PresentationCaps, PresentationMode, PresentationPolicy, Rect, RovingFocus, TypeaheadBuffer,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

nativeview_test_support::install_counting_allocator!();

#[test]
fn presentation_policy_resolve_is_zero_alloc() {
    let env = TraitEnvironment::default()
        .with::<PlatformOs>(PlatformOs::Ios)
        .with::<HostToolkit>(HostToolkit::UiKit)
        .with::<SizeClass>(SizeClass::Compact);
    let policy = PresentationPolicy::ADAPTIVE;

    let ((), stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let mode = policy
                .resolve_in(&env)
                .with_capabilities(PresentationCaps::ALL);
            assert_eq!(mode, PresentationMode::Native);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "PresentationPolicy::resolve_in must be 0-alloc"
    );
}

#[test]
fn roving_focus_tab_index_and_typeahead_hot_paths_are_zero_alloc() {
    let roving = RovingFocus::with_items(
        Orientation::Horizontal,
        ["a", "b", "c", "d"].into_iter().map(FocusableEntry::new),
    );
    let mut ta = TypeaheadBuffer::new();
    let labels = ["Alpha", "Beta", "Gamma", "Delta"];
    // Prime buffer capacity once; steady-state lookups are strictly 0-alloc.
    assert!(ta.push_key("g", 0));

    let ((), stats) = measure_allocs(|| {
        for i in 0..500u64 {
            assert_eq!(roving.tab_index_for(0), 0);
            assert_eq!(roving.tab_index_for(1), -1);
            assert!(ta.push_key("b", 1_000 + i * 1_000));
            assert_eq!(
                ta.match_option(&labels, Some(0), |s| s, |_| false),
                Some(1)
            );
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "RovingFocus::tab_index_for and TypeaheadBuffer steady-state queries must be 0-alloc"
    );
}

#[test]
fn choice_group_nav_and_tab_stop_hot_paths_are_zero_alloc() {
    let disabled = [true, false, false, true, false, false, true, false];
    let (hits, stats) = measure_allocs(|| {
        let mut hits = 0usize;
        for i in 0..500usize {
            let cur = Some(i % disabled.len());
            hits += choice_nav_index(
                disabled.len(),
                cur,
                "ArrowRight",
                Orientation::Horizontal,
                i % 2 == 1,
                true,
                |idx| disabled[idx],
            )
            .is_some() as usize;
            hits += choice_nav_index_any_axis(
                disabled.len(),
                cur,
                "ArrowDown",
                false,
                true,
                |idx| disabled[idx],
            )
            .is_some() as usize;
            hits += choice_tab_stop(disabled.len(), |idx| idx == 4, |idx| disabled[idx])
                .is_some() as usize;
        }
        hits
    });
    assert_eq!(hits, 1_500);
    assert_eq!(
        stats.allocs, 0,
        "choice_nav_index / choice_nav_index_any_axis / choice_tab_stop must be strictly 0-alloc"
    );
}

#[test]
fn hover_corridor_pointer_move_hot_path_is_zero_alloc() {
    let trigger = Rect::new(40.0, 100.0, 150.0, 32.0);
    let submenu = Rect::new(200.0, 100.0, 180.0, 200.0);
    let desc = [Rect::new(380.0, 140.0, 160.0, 160.0)];
    let mut corridor = HoverCorridor::new(CorridorConfig::default());

    let ((), stats) = measure_allocs(|| {
        for i in 0..1_000u64 {
            assert!(corridor.arm(
                PointerSample::mouse(140.0, 116.0, i * 100_000),
                Some(trigger),
                Some(submenu),
            ));
            let d1 = corridor.on_pointer_move(
                PointerSample::mouse(170.0, 155.0, i * 100_000 + 16_000),
                Some(trigger),
                Some(submenu),
                &desc,
            );
            assert!(matches!(d1, CorridorDecision::Hold { .. }));
            let d2 = corridor.on_pointer_move(
                PointerSample::mouse(215.0, 200.0, i * 100_000 + 32_000),
                Some(trigger),
                Some(submenu),
                &desc,
            );
            assert_eq!(d2, CorridorDecision::InsideTarget);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "HoverCorridor arm + on_pointer_move hot path must be strictly 0-alloc"
    );
}

#[test]
fn compound_primitives_mount_cleanly_in_headless() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        dialog::Root::builder()
            .default_open(true)
            .children(AnyView::new(
                popover::Root::builder()
                    .default_open(true)
                    .children(AnyView::new(
                        tabs::Root::builder()
                            .default_value("one".to_owned())
                            .children(AnyView::new(
                                switch::Root::builder()
                                    .default_checked(true)
                                    .children(AnyView::new(
                                        select::Root::builder()
                                            .default_value(Some("a".to_owned()))
                                            .children(AnyView::new((
                                                dropzone::Root::builder()
                                                    .children(AnyView::new(Text("dz")))
                                                    .build(),
                                                combobox::Root::builder()
                                                    .children(AnyView::new(
                                                        combobox::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                toast::Provider::builder()
                                                    .children(AnyView::new(
                                                        toast::Viewport::builder()
                                                            .children(AnyView::new(Text("t")))
                                                            .build(),
                                                    ))
                                                    .build(),
                                                number_field::Root::builder()
                                                    .children(AnyView::new(
                                                        number_field::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                pin_input::Root::builder()
                                                    .length(4)
                                                    .children(AnyView::new(
                                                        pin_input::Slot::builder().index(0).build(),
                                                    ))
                                                    .build(),
                                                tag_input::Root::builder()
                                                    .children(AnyView::new(
                                                        tag_input::Input::builder().build(),
                                                    ))
                                                    .build(),
                                                field::Root::builder()
                                                    .children(AnyView::new((
                                                        field::Control::builder()
                                                            .children(AnyView::new(Text("c")))
                                                            .build(),
                                                        field::Error::builder()
                                                            .children(ChildrenFn::new(|| {
                                                                Text("err")
                                                            }))
                                                            .build(),
                                                    )))
                                                    .build(),
                                            )))
                                            .build(),
                                    ))
                                    .build(),
                            ))
                            .build(),
                    ))
                    .build(),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(surface.store().live_nodes().count() > 0);
}

#[test]
fn sheet_drag_and_presenter_hot_path_is_zero_alloc() {
    use nativeview_primitives::{
        PresenterEffectConfig, SheetDetent, SheetEdge, SheetPresenterState, SheetState,
    };
    use nativeview_tables::tables::Side;
    use nativeview_tables::LayoutDirection;

    let mut st = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        900.0,
    )
    .with_open_immediate(true);
    let mut presenter = SheetPresenterState::new(PresenterEffectConfig::blurred(8.0));
    let tok = presenter.register(Side::Bottom, 1.0, None);

    st.begin_drag(true);
    let ((), stats) = measure_allocs(|| {
        for i in 0..200 {
            let dy = (i as f32) * 1.5;
            let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, dy, 0.0);
            presenter.update(tok, Side::Bottom, st.progress(), None);
            let _ = presenter.evaluate(false);
        }
        let _ = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 200.0, true);
        for _ in 0..120 {
            let _ = st.step(1.0 / 60.0);
            presenter.update(tok, Side::Bottom, st.progress(), None);
            let _ = presenter.evaluate(false);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "SheetState drag + spring + SheetPresenterState hot path must be 0-alloc"
    );
}

#[test]
fn island_toast_spring_morph_retarget_and_swipe_hot_path_is_zero_alloc() {
    use nativeview_abi::DisplayCutout;
    use nativeview_interop::SafeAreaInsets;
    use nativeview_primitives::toast::{resolve_island_geometry, IslandToastPhysics};

    let di = DisplayCutout::dynamic_island(393.0);
    let notch = DisplayCutout::macbook_notch(1280.0);
    let ph = DisplayCutout::android_punch_hole(412.0);
    let sa = SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0);
    let mut phys = IslandToastPhysics::new();

    let ((), stats) = measure_allocs(|| {
        for cycle in 0..20u64 {
            let cutout = match cycle % 3 {
                0 => di,
                1 => notch,
                _ => ph,
            };
            let g1 = resolve_island_geometry(cutout, sa, 393.0, 336.0, 56.0);
            let g2 = resolve_island_geometry(cutout, sa, 393.0, 356.0, 84.0);
            phys.present(cycle * 2 + 1, g1, true);
            for _ in 0..8 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
            // Mid-flight retarget
            phys.present(cycle * 2 + 2, g2, true);
            for _ in 0..40 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
            // Swipe up + dismiss
            phys.begin_drag(80.0, 0);
            phys.update_drag(-14.0, 66.0, 16);
            phys.update_drag(-32.0, 48.0, 32);
            let _ = phys.end_drag();
            for _ in 0..60 {
                let _ = phys.step(1.0 / 60.0);
                let _ = phys.frame();
            }
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "IslandToastPhysics spring morphing, mid-flight retargeting, and swipe-up dismiss must be strictly 0-alloc"
    );
}

#[test]
fn pin_input_state_hot_paths_are_zero_alloc() {
    use nativeview_primitives::pin_input::PinInputState;

    let mut st = PinInputState::new(6, true);
    let ((), stats) = measure_allocs(|| {
        for _ in 0..500 {
            assert!(st.insert_text("3"));
            assert!(st.insert_text("31-342"));
            assert!(st.is_complete());
            assert!(st.is_group_filled(0, 3));
            assert!(st.is_group_filled(3, 6));
            assert!(st.value_matches_filtered("331-342"));
            st.focus(1);
            assert!(st.is_group_active(0, 3));
            assert!(st.apply_text_input("331342", "3313429"));
            assert!(st.set_slot(2, '0'));
            assert!(st.delete());
            assert!(st.backspace());
            st.move_visual(1, false);
            st.move_visual(-1, true);
            assert!(st.set_value("123-456"));
            assert!(st.apply_text_input("123456", ""));
            assert!(st.is_empty());
            assert!(!st.clear());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "PinInputState edits, paste reconciliation, clear, delete, backspace, and navigation must be strictly 0-alloc"
    );
}

#[test]
fn find_in_page_scroll_lookup_and_selection_geometry_are_zero_alloc() {
    use nativeview_layout::{CaretRect, TextCluster, TextLayout, TextLine};
    use nativeview_primitives::{FindInPageController, SelectionController};

    let mut sel = SelectionController::new();
    for i in 0..32 {
        sel.register_paragraph(format!("p{i}"), "Apple banana apple orange APPLE");
    }
    let mut find = FindInPageController::new();
    find.open();
    find.set_query("apple", sel.paragraphs());
    assert_eq!(find.match_count(), 96);

    // Multi-line mixed-bidi layout with varying selection ranges across warm calls.
    let text = "Hello שלום world\nLine two العربية end";
    let b0 = "Hello ".len();
    let b1 = "Hello שלום".len();
    let b2 = "Hello שלום world".len();
    let l1 = b2 + 1;
    let b3 = l1 + "Line two ".len();
    let b4 = b3 + "العربية".len();
    let layout = TextLayout {
        lines: vec![
            TextLine { start: 0, end: b2, y: 0.0, height: 18.0, rtl: false, clusters: 0..3 },
            TextLine { start: l1, end: text.len(), y: 18.0, height: 18.0, rtl: false, clusters: 3..6 },
        ],
        clusters: vec![
            TextCluster { start: 0, end: b0, x: 0.0, width: 40.0, rtl: false },
            TextCluster { start: b0, end: b1, x: 40.0, width: 32.0, rtl: true },
            TextCluster { start: b1, end: b2, x: 72.0, width: 42.0, rtl: false },
            TextCluster { start: l1, end: b3, x: 0.0, width: 52.0, rtl: false },
            TextCluster { start: b3, end: b4, x: 52.0, width: 44.0, rtl: true },
            TextCluster { start: b4, end: text.len(), x: 96.0, width: 28.0, rtl: false },
        ],
        cells: false,
    };
    let ranges = [0..b1, b0..b2, 0..text.len(), b0..b4, l1..text.len()];
    let hit_pts = [(4.0f32, 8.0f32), (48.0, 8.0), (92.0, 8.0), (24.0, 28.0), (76.0, 28.0)];
    let mut rects: Vec<CaretRect> = Vec::with_capacity(16);
    // Warm up once before measuring steady-state allocations.
    let _ = layout.selection_geometry_into(text, 0..text.len(), true, true, &mut rects);
    let _ = layout.hit(text, 48.0, 8.0);

    let ((), stats) = measure_allocs(|| {
        for i in 0..200 {
            for p in 0..32 {
                assert_eq!(find.matches_for_paragraph(p).len(), 3);
            }
            assert!(find.next_match().is_some());
            assert!(find.prev_match().is_some());
            assert!(find.current_match_display().is_some());
            let (hx, hy) = hit_pts[i % hit_pts.len()];
            let hit = layout.hit(text, hx, hy);
            assert!(text.is_char_boundary(hit.byte_offset));
            let r = ranges[i % ranges.len()].clone();
            let (sh, eh) = layout.selection_geometry_into(text, r, true, true, &mut rects);
            assert!(sh.is_some() && eh.is_some());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "FindInPageController scroll lookups/navigation, TextLayout::hit, and mixed-bidi selection_geometry_into must be strictly 0-alloc"
    );

    // Warm SelectionController::sync_highlights must also reuse all scratch buffers with 0 allocs.
    let mut store = nativeview_store::NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let n0 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.append_child(nativeview_store::NodeId::ROOT, n);
        tx.commit_into(&mut changes);
        n
    };
    let mut pub_sel = SelectionController::new();
    pub_sel.register_paragraph_with_options(
        "p0",
        "Apple banana apple",
        Some(n0),
        nativeview_tables::tables::UserSelect::Text,
    );
    pub_sel.select_all();
    let mut pub_find = FindInPageController::new();
    pub_find.open();
    pub_find.set_query("apple", pub_sel.paragraphs());
    // Warm up BOTH ping-pong highlight buffers AND ResourceStore commit/recycling scratch across
    // two distinct changing ranges before measuring steady-state allocations.
    for (s, e) in [(0usize, 5usize), (6, 12)] {
        pub_sel.begin_drag(nativeview_primitives::SelectionPoint::new(0, s));
        pub_sel.update_drag(nativeview_primitives::SelectionPoint::new(0, e));
        pub_sel.end_drag();
        let mut tx = store.tx();
        pub_sel.sync_highlights(&mut tx, Some(&pub_find), false);
        tx.commit_into(&mut changes);
    }
    let sel_ranges = [(0usize, 5usize), (6, 12), (0, 18), (2, 10)];
    let ((), sync_stats) = measure_allocs(|| {
        for i in 0..32 {
            let (s, e) = sel_ranges[i % sel_ranges.len()];
            pub_sel.begin_drag(nativeview_primitives::SelectionPoint::new(0, s));
            pub_sel.update_drag(nativeview_primitives::SelectionPoint::new(0, e));
            pub_sel.end_drag();
            let mut tx = store.tx();
            pub_sel.sync_highlights(&mut tx, Some(&pub_find), false);
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        sync_stats.allocs, 0,
        "Warm SelectionController::sync_highlights publication across changing ranges must be strictly 0-alloc"
    );

    // Warm same-paragraph `ScrollIntoViewController::scroll_to_node_range` navigation must be 0-alloc.
    let mut tall_text = String::from("needle top");
    for i in 0..24 { tall_text.push_str(&format!("\nline {i} content")); }
    tall_text.push_str("\nneedle bottom");
    let m1 = 0usize..6usize;
    let m2_start = tall_text.rfind("needle").expect("bottom needle");
    let m2 = m2_start..(m2_start + 6);
    let ctl_cell: std::rc::Rc<std::cell::Cell<Option<nativeview_primitives::ScrollIntoViewController>>> = Default::default();
    let target_cell: std::rc::Rc<std::cell::Cell<Option<nativeview_store::NodeId>>> = Default::default();
    let (cc, tc) = (std::rc::Rc::clone(&ctl_cell), std::rc::Rc::clone(&target_cell));
    let scroller_ref_cell: std::rc::Rc<std::cell::Cell<Option<nativeview_store::NodeId>>> = Default::default();
    let sc_capture = std::rc::Rc::clone(&scroller_ref_cell);
    let body = tall_text.clone();
    let mut surface = nativeview_view::ReactiveSurface::new(nativeview_abi::SurfaceId::ROOT, move || {
        use nativeview_style::TypedStyle;
        use nativeview_tables::tables::ScrollAxes;
        use nativeview_view::{Node, ScrollProps, Text};
        let ctl = nativeview_primitives::use_scroll_into_view_controller(
            nativeview_primitives::ScrollIntoViewOptions::nearest()
                .behavior(nativeview_primitives::ScrollIntoViewBehavior::Instant),
        );
        cc.set(Some(ctl));
        let sc_ref = nativeview_view::use_node_ref();
        let target_ref = nativeview_view::use_node_ref();
        let tc2 = std::rc::Rc::clone(&tc);
        let sc2 = std::rc::Rc::clone(&sc_capture);
        nativeview_reactive::create_effect(move || {
            if let Some(id) = sc_ref.get() { sc2.set(Some(id)); }
            if let Some(id) = target_ref.get() { tc2.set(Some(id)); }
        });
        Node::new()
            .node_ref(sc_ref)
            .style(TypedStyle::col().width_px(200.0).height_px(100.0).font_size(18.0))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .with(ctl.container())
            .child(
                Node::new()
                    .style(TypedStyle::col().width_px(200.0).flex_shrink(0.0))
                    .child(Text(body.clone()).node_ref(target_ref)),
            )
    });
    let mut bk = nativeview_backend_headless::HeadlessBackend::new();
    use nativeview_engine::StoreBackend;
    bk.set_viewport(nativeview_abi::SurfaceId::ROOT, nativeview_engine::Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 });
    let mut ev_buf = nativeview_abi::EventBatchBuf::new();
    let pump = |surf: &mut nativeview_view::ReactiveSurface, b: &mut nativeview_backend_headless::HeadlessBackend, ev: &mut nativeview_abi::EventBatchBuf, f: u64| {
        surf.commit_to(nativeview_abi::FrameId(f), b).expect("pump");
        ev.clear();
        let _ = b.drain_events(ev);
        if !ev.is_empty() { let _ = surf.dispatch_events(ev.as_validated()); }
    };
    for f in 1..=2 { pump(&mut surface, &mut bk, &mut ev_buf, f); }
    let ctl = ctl_cell.get().expect("ctl");
    let scroller_id = scroller_ref_cell.get().expect("scroller_id");
    let target_id = target_cell.get().expect("target_id");
    // First call lazily subscribes `target_id` to layout metrics; pump & dispatch so metrics arrive!
    surface.run_in_runtime(|| ctl.scroll_to_node_range(target_id, m2.start, m2.end));
    for f in 3..=4 { pump(&mut surface, &mut bk, &mut ev_buf, f); }
    let warm_y_bottom = surface.store().row::<nativeview_tables::tables::Scroll>(scroller_id).requested_scroll_y().expect("scrolled bottom");
    assert!(warm_y_bottom > 100.0, "warmup must genuinely scroll to bottom match, got {warm_y_bottom}");
    surface.run_in_runtime(|| ctl.scroll_to_node_range(target_id, m1.start, m1.end));
    let _ = surface.reconcile(nativeview_abi::FrameId(5));
    let warm_y_top = surface.store().row::<nativeview_tables::tables::Scroll>(scroller_id).requested_scroll_y().expect("scrolled top");
    assert!(warm_y_top < warm_y_bottom - 100.0, "warmup must scroll back to top match ({warm_y_top} vs {warm_y_bottom})");

    let seq_before = surface.store().row::<nativeview_tables::tables::Scroll>(scroller_id).requested_scroll_seq();
    let ((), nav_stats) = measure_allocs(|| {
        for i in 0..16u64 {
            let r = if i % 2 == 0 { &m2 } else { &m1 };
            surface.run_in_runtime(|| ctl.scroll_to_node_range(target_id, r.start, r.end));
            let _ = surface.reconcile(nativeview_abi::FrameId(10 + i));
            let y = surface.store().row::<nativeview_tables::tables::Scroll>(scroller_id).requested_scroll_y().unwrap_or(-1.0);
            if i % 2 == 0 {
                assert!(y > 100.0, "even step must scroll to bottom match");
            } else {
                assert!(y < 20.0, "odd step must scroll to top match");
            }
        }
    });
    let seq_after = surface.store().row::<nativeview_tables::tables::Scroll>(scroller_id).requested_scroll_seq();
    assert!(seq_after >= seq_before + 16, "scroll request sequence must advance on every measured navigation ({seq_before} -> {seq_after})");
    assert_eq!(
        nav_stats.allocs, 0,
        "Warm repeated same-paragraph scroll_to_node_range navigation must be strictly 0-alloc"
    );
}
