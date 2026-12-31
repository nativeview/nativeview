//! Deterministic Skia rasterization, `CollectionView` table/board menu, and `TooltipGroup`
//! `morph_delta` cleanup tests for Wave 12E-2 (zero `thread::sleep`, zero `/tmp` artifacts).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput,
    PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_collection_view::prelude::*;
use nativeview_engine::{StoreBackend, Viewport as EngineViewport};
use nativeview_interop::traits::{
    HostToolkit, ReactiveTraitStore, ReducedMotion, TraitStore,
};
use nativeview_layout::TaffyStoreLayout;
use nativeview_query::{
    EntityRow, EntityStore, EntityValue, FieldMap, ManualClock, MutationQueue, Shared,
    SnapshotStamp,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ReactiveSurface, Text, TraitProvider, view};

#[test]
fn skia_deterministic_adaptive_overlay_motion_renders_curves_reversal_and_reduced_motion() {
    // 1. Real Popover + Tooltip rendered through SkiaBackend under HostToolkit::Skia:
    //    verify zero viewport clipping, animated entry frame, and instant ReducedMotion snap.
    let tip_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let pop_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
    let (tc, pc, trc) = (
        Rc::clone(&tip_slot),
        Rc::clone(&pop_slot),
        Rc::clone(&traits_slot),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
        let traits = ReactiveTraitStore::new(TraitStore::default());
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
        *trc.borrow_mut() = Some(traits.clone());
        let tip_open = Signal::new(false);
        let pop_open = Signal::new(false);
        tc.set(Some(tip_open));
        pc.set(Some(pop_open));
        TraitProvider::new(
            traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Node(style: TypedStyle::row().padding(40.0).gap(140.0).width_px(760.0).height_px(440.0).bg(ColorRgba::rgb(246, 247, 250))) {
                        Tooltip(
                            content: "Copy",
                            open: tip_open,
                            overlay_size: Size::new(72.0, 28.0),
                            position_options: PositionOptions::new(Placement::BottomStart).with_offset(8.0),
                            test_id: "vis-tip",
                        ) {
                            Button(label: "Copy")
                        }
                        Popover(
                            open: pop_open,
                            trigger_label: "Workspace Settings",
                            overlay_size: Size::new(360.0, 250.0),
                            placement: Placement::BottomStart,
                            test_id: "vis-pop",
                        ) {
                            Node(style: TypedStyle::col().width_px(360.0).height_px(250.0).padding(16.0).gap(8.0)) {
                                Text("Workspace Preferences")
                                Text("Size- and distance-aware adaptive overlay motion.")
                            }
                        }
                    }
                }
            },
        )
    });

    let mut skia = SkiaBackend::with_layout_and_text_engine(
        TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        EngineViewport {
            width: 760.0,
            height: 440.0,
            scale_factor: 1.0,
        },
    );
    let mut pixels = PixelBuffer::new(760, 440);
    surface.commit_to(FrameId(1), &mut skia).unwrap();
    skia.rasterize(&mut pixels, ColorRgba::rgb(246, 247, 250));

    let traits = traits_slot.borrow().clone().unwrap();
    let tip_open = tip_slot.get().unwrap();
    let pop_open = pop_slot.get().unwrap();
    surface.run_in_runtime(|| {
        tip_open.set(true);
        pop_open.set(true);
    });
    surface.commit_to(FrameId(2), &mut skia).unwrap();
    skia.rasterize(&mut pixels, ColorRgba::rgb(246, 247, 250));

    for (label, tid) in [("tooltip", "vis-tip-bubble"), ("popover", "vis-pop-content")] {
        let node = surface.store().find_by_test_id(tid).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        assert!(vis.opacity() < 0.05, "{label} must begin entering animated");
        let r = skia.layout_of(node).expect("overlay layout rect");
        assert!(
            r.x >= 0.0 && r.y >= 0.0 && r.x + r.width <= 760.5 && r.y + r.height <= 440.5,
            "{label} clipped outside viewport: {r:?}"
        );
    }

    // ReducedMotion(true) mid-flight snaps both to full opacity=1.0, scale=1.0, zero offset!
    surface.run_in_runtime(|| traits.set::<ReducedMotion>(true));
    surface.commit_to(FrameId(3), &mut skia).unwrap();
    skia.rasterize(&mut pixels, ColorRgba::rgb(246, 247, 250));
    for tid in ["vis-tip-bubble", "vis-pop-content"] {
        let node = surface.store().find_by_test_id(tid).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        let tr = surface.store().try_row::<Transform>(node).unwrap();
        assert_eq!((vis.opacity(), tr.scale_x(), tr.translate_y()), (1.0, 1.0, 0.0));
    }

    // 2. Deterministic frame-stepped Skia curve comparison (zero thread::sleep!):
    //    compact Tooltip (72x28) vs large Popover (360x250) stepped by exact 5 * 16ms = 80ms,
    //    followed by C0-continuous mid-flight reversal on Popover and full settle.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (tip_n, pop_n) = {
        let mut tx = store.tx();
        let t = tx.create();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[t, p]);
        tx.edit::<Layout>(t).width(Length::points(72.0)).height(Length::points(28.0));
        tx.edit::<Visual>(t).background(Rgba::rgb(24, 24, 27));
        tx.edit::<Layout>(p).width(Length::points(360.0)).height(Length::points(250.0));
        tx.edit::<Visual>(p).background(Rgba::rgb(255, 255, 255));
        tx.commit_into(&mut changes);
        (t, p)
    };
    let mut tip_st = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_TOOLTIP);
    let mut pop_st = OverlayMotionState::new(false, OverlayMotionConfig::ADAPTIVE_STANDARD);
    assert!(tip_st.set_open_with_timing(
        true,
        false,
        None,
        OverlayGeometry::from_size(72.0, 28.0),
        None,
        None,
        true,
        100.0,
    ));
    assert!(pop_st.set_open_with_timing(
        true,
        false,
        None,
        OverlayGeometry::from_size(360.0, 250.0),
        None,
        None,
        true,
        100.0,
    ));
    let mut curve_skia = SkiaBackend::new();
    curve_skia.set_viewport(
        SurfaceId::ROOT,
        EngineViewport { width: 480.0, height: 320.0, scale_factor: 1.0 },
    );
    let mut curve_px = PixelBuffer::new(480, 320);

    for _ in 0..5 {
        let _ = tip_st.step(16.0);
        let _ = pop_st.step(16.0);
        let tf = tip_st.frame(Placement::BottomStart, false);
        let pf = pop_st.frame(Placement::BottomStart, false);
        let mut tx = store.tx();
        OverlayMotionState::write_frame_tables(&mut tx, tip_n, &tf);
        OverlayMotionState::write_frame_tables(&mut tx, pop_n, &pf);
        tx.commit_into(&mut changes);
        curve_skia.commit(&store, &changes).unwrap();
    }
    curve_skia.rasterize(&mut curve_px, ColorRgba::rgb(246, 247, 250));
    let tip_op_80 = store.try_row::<Visual>(tip_n).unwrap().opacity();
    let pop_op_80 = store.try_row::<Visual>(pop_n).unwrap().opacity();
    assert!(
        tip_op_80 > pop_op_80 + 0.08,
        "at exact 80ms compact tooltip must be further along than large popover: tip={tip_op_80} pop={pop_op_80}"
    );

    // Mid-flight reversal of large Popover at t=80ms -> exact C0 opacity/scale continuity!
    let pop_before_rev = pop_st.frame(Placement::BottomStart, false);
    assert!(pop_st.set_open_with_timing(
        false,
        false,
        None,
        OverlayGeometry::ZERO,
        None,
        None,
        true,
        400.0,
    ));
    let pop_after_rev = pop_st.frame(Placement::BottomStart, false);
    assert!((pop_after_rev.opacity - pop_before_rev.opacity).abs() < 1e-4);
    assert!((pop_after_rev.scale - pop_before_rev.scale).abs() < 1e-4);

    for _ in 0..20 {
        let _ = tip_st.step(16.0);
        let _ = pop_st.step(16.0);
    }
    assert_eq!((tip_st.phase(), pop_st.phase()), (OverlayMotionPhase::Open, OverlayMotionPhase::Closed));
}

#[test]
fn collection_table_and_board_menus_wire_ambient_adaptive_and_visit_decay() {
    let lead = ChoiceOption::new("lead").named("Lead").tinted(Tint::Gray);
    let won = ChoiceOption::new("won").named("Won").tinted(Tint::Hue(150));
    let schema = Schema::new(
        "deals",
        vec![
            Field::new("title", FieldType::Text).named("Title"),
            Field::new("stage", FieldType::choice([lead, won])).named("Stage"),
        ],
    )
    .expect("unique field ids");
    let rows = vec![
        EntityRow::new(
            "a",
            FieldMap::from([
                ("title".into(), EntityValue::Text("Acme".into())),
                ("stage".into(), EntityValue::Text("lead".into())),
            ]),
            1,
        ),
        EntityRow::new(
            "b",
            FieldMap::from([
                ("title".into(), EntityValue::Text("Beta".into())),
                ("stage".into(), EntityValue::Text("won".into())),
            ]),
            1,
        ),
    ];

    for (kind, trigger_tid, surface_id) in [
        ("table", "deals-grid", "deals-menu"),
        ("board", "deals-lanes", "deals-menu"),
    ] {
        let visit_store = MemoryVisitStore::default();
        let policy = VisitDecayPolicy::new(1, 1);
        let entity_store = EntityStore::with_outbox(
            Shared::new(ManualClock::new(1_000)),
            MutationQueue::with_client_id(1),
        );
        entity_store.apply_table_snapshot("deals", rows.clone(), SnapshotStamp::new(1, 1), true);
        let traits_slot: Rc<RefCell<Option<ReactiveTraitStore>>> = Rc::new(RefCell::new(None));
        let trc = Rc::clone(&traits_slot);
        let vs_in = visit_store.clone();
        let schema_in = schema.clone();

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
            provide_visit_decay(VisitDecayContext::new(vs_in.clone(), policy));
            let traits = ReactiveTraitStore::new(TraitStore::default());
            traits.set::<HostToolkit>(HostToolkit::Skia);
            traits.set::<ReducedMotion>(false);
            *trc.borrow_mut() = Some(traits.clone());

            let mut view_spec = ViewSpec {
                fields: vec!["title".into(), "stage".into()],
                ..ViewSpec::default()
            };
            view_spec.layout.kind = kind.to_owned();
            if kind == "board" {
                view_spec.groups = vec![Group::new("stage")];
            }
            let spec_sig = LocalSignal::new(view_spec);
            let rules_sig = LocalSignal::new(Rules::default());
            let env_sig = LocalSignal::new(Environment::default());
            let table = use_collection(&entity_store, schema_in.clone(), move || env_sig.get())
                .use_table(spec_sig, move || rules_sig.get());
            TraitProvider::new(
                traits,
                view! {
                    ThemeProvider(theme: Theme::LIGHT) {
                        CollectionView(table: table, test_id: "deals")
                    }
                },
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        let mut ts = 10u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        // Give the collection root/container desktop dimensions so table/board layouts stay active.
        for tid in ["deals-root", "deals-table", "deals-body", "deals-board"] {
            if let Some(node) = surface.store().find_by_test_id(tid) {
                let mut ev = EventBatchBuf::new();
                ts += 10;
                ev.push_resize(SurfaceId::ROOT, node, TimestampUs(ts), 1_000.0, 700.0);
                surface.dispatch_events(ev.as_validated());
                frame += 1;
                surface.commit_to(FrameId(frame), &mut headless).unwrap();
            }
        }
        let traits = traits_slot.borrow().clone().unwrap();

        let send_key = |s: &mut ReactiveSurface,
                        h: &mut HeadlessBackend,
                        f: &mut u64,
                        t: &mut u64,
                        tid: &str,
                        key: &str,
                        alt: bool| {
            let node = s.store().find_by_test_id(tid).unwrap_or_else(|| panic!("missing {tid}"));
            let mut ev = EventBatchBuf::new();
            *t += 10;
            let flags = if alt { EventFlags::MOD_ALT } else { EventFlags::EMPTY };
            ev.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(*t),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(ev.as_validated());
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
        };

        if kind == "board" {
            // Move selection onto the first card so Alt+ArrowDown opens the card menu.
            send_key(&mut surface, &mut headless, &mut frame, &mut ts, trigger_tid, "ArrowDown", false);
        }
        // Visit 1: open menu via Alt+ArrowDown -> enters animated (opacity < 0.05) and records visit 1.
        send_key(&mut surface, &mut headless, &mut frame, &mut ts, trigger_tid, "ArrowDown", true);
        assert_eq!(visit_store.load(surface_id), Some(1), "{kind} visit 1");
        let menu_n = surface.store().find_by_test_id("deals-menu").expect("deals-menu mounted");
        let vis1 = surface.store().try_row::<Visual>(menu_n).unwrap();
        assert!(vis1.opacity() < 0.05, "{kind} menu visit 1 must enter animated");

        // Close synchronously via ReducedMotion + Escape on the collection trigger, then reopen Visit 2 (> drop_after_visits = 1).
        surface.run_in_runtime(|| traits.set::<ReducedMotion>(true));
        send_key(&mut surface, &mut headless, &mut frame, &mut ts, trigger_tid, "Escape", false);
        assert!(
            surface.store().find_by_test_id("deals-menu").is_none(),
            "{kind} deals-menu must unmount synchronously under ReducedMotion"
        );
        surface.run_in_runtime(|| traits.set::<ReducedMotion>(false));

        // Visit 2 (> drop_after_visits = 1): snaps immediately to opacity == 1.0!
        send_key(&mut surface, &mut headless, &mut frame, &mut ts, trigger_tid, "ArrowDown", true);
        assert_eq!(visit_store.load(surface_id), Some(2), "{kind} visit 2");
        let menu_n2 = surface.store().find_by_test_id("deals-menu").expect("deals-menu visit 2");
        let vis2 = surface.store().try_row::<Visual>(menu_n2).unwrap();
        assert_eq!(vis2.opacity(), 1.0, "{kind} menu past drop_after_visits must snap to 1.0");
    }

    // P2-1: Explicit `test_id: "nv-collection-orders"` preserves visit decay (no prefix false
    // negative), while anonymous and whitespace-only `test_id: "   "` record ZERO keys!
    #[derive(Clone, Default)]
    struct TrackingStore {
        inner: MemoryVisitStore,
        keys: Rc<RefCell<Vec<String>>>,
    }
    impl VisitCounterStore for TrackingStore {
        fn load(&self, surface: &str) -> Option<u32> {
            self.inner.load(surface)
        }
        fn save(&self, surface: &str, count: u32) -> bool {
            self.keys.borrow_mut().push(surface.to_owned());
            self.inner.save(surface, count)
        }
    }
    for (explicit_tid, expected_key) in [
        (Some("nv-collection-orders"), Some("nv-collection-orders-menu")),
        (Some("   "), None),
        (None, None),
    ] {
        let tracker = TrackingStore::default();
        let entity_store = EntityStore::with_outbox(
            Shared::new(ManualClock::new(1_000)),
            MutationQueue::with_client_id(1),
        );
        entity_store.apply_table_snapshot("deals", rows.clone(), SnapshotStamp::new(1, 1), true);
        let tr_in = tracker.clone();
        let sch_in = schema.clone();
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            provide_overlay_motion_adaptive(AdaptiveDurationSpec::OVERLAY);
            provide_visit_decay(VisitDecayContext::new(tr_in.clone(), VisitDecayPolicy::new(1, 4)));
            let mut spec = ViewSpec { fields: vec!["title".into()], ..ViewSpec::default() };
            spec.layout.kind = "table".to_owned();
            let spec_sig = LocalSignal::new(spec);
            let rules_sig = LocalSignal::new(Rules::default());
            let env_sig = LocalSignal::new(Environment::default());
            let table = use_collection(&entity_store, sch_in.clone(), move || env_sig.get())
                .use_table(spec_sig, move || rules_sig.get());
            let view_node = match explicit_tid {
                Some(tid) => AnyView::new(CollectionView::builder().table(table).test_id(tid).build()),
                None => AnyView::new(CollectionView::builder().table(table).build()),
            };
            view! { ThemeProvider(theme: Theme::LIGHT) { {view_node} } }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let grid_n = surface
            .store()
            .live_nodes()
            .into_iter()
            .find(|&n| {
                surface
                    .store()
                    .try_row::<nativeview_tables::tables::DebugId>(n)
                    .is_some_and(|d| d.test_id().ends_with("-grid"))
            })
            .expect("table grid node");
        let mut ev = EventBatchBuf::new();
        ev.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: grid_n,
            timestamp: TimestampUs(20),
            key: "ArrowDown",
            code: "ArrowDown",
            flags: EventFlags::MOD_ALT,
            key_code: 0,
        });
        surface.dispatch_events(ev.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        let expected: Vec<String> = expected_key.into_iter().map(str::to_owned).collect();
        assert_eq!(
            *tracker.keys.borrow(),
            expected,
            "CollectionView test_id={explicit_tid:?} visit keys mismatch"
        );
    }
}

#[test]
fn hover_intent_clears_morph_delta_on_close() {
    use nativeview_primitives::hover_intent::{
        HoverIntentController, HoverIntentGroupConfig, HoverIntentKind,
        provide_hover_intent_group_for, use_hover_intent_with_kind,
    };
    use nativeview_reactive::Callback;

    type MorphDeltaCell = Rc<Cell<Option<Option<(f32, f32)>>>>;

    let open_b_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let hi_b_slot: Rc<Cell<Option<HoverIntentController>>> = Rc::new(Cell::new(None));
    let delta_seen_during_peer_close: MorphDeltaCell = Rc::new(Cell::new(None));
    let (obc, hbc, pcc) = (
        Rc::clone(&open_b_slot),
        Rc::clone(&hi_b_slot),
        Rc::clone(&delta_seen_during_peer_close),
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let _ = provide_hover_intent_group_for(
            HoverIntentKind::Tooltip,
            HoverIntentGroupConfig {
                open_delay_ms: Some(0),
                close_delay_ms: Some(0),
                warm_window_ms: Some(400),
            },
        );
        let open_a = Signal::new(false);
        let open_b = Signal::new(false);
        let open_c = Signal::new(false);
        obc.set(Some(open_b));
        let hi_a = use_hover_intent_with_kind(
            HoverIntentKind::Tooltip,
            move || open_a.get(),
            || (0, 0),
            Callback::new(move |v| open_a.set(v)),
        );
        let hbc_cb = Rc::clone(&hbc);
        let pcc_cb = Rc::clone(&pcc);
        let hi_b = use_hover_intent_with_kind(
            HoverIntentKind::Tooltip,
            move || open_b.get(),
            || (0, 0),
            Callback::new(move |v| {
                if !v && let Some(hb) = hbc_cb.get() {
                    // P3-1: Under FlushMode::Manual, `peer_close` must clear `morph_delta` BEFORE
                    // invoking `on_open_change(false)` so synchronous listeners see `None`!
                    pcc_cb.set(Some(hb.morph_delta()));
                }
                open_b.set(v);
            }),
        );
        let hi_c = use_hover_intent_with_kind(
            HoverIntentKind::Tooltip,
            move || open_c.get(),
            || (0, 0),
            Callback::new(move |v| open_c.set(v)),
        );
        hbc.set(Some(hi_b));
        let trig_a = hi_a
            .bind_trigger(
                nativeview_view::Node::new()
                    .test_id("morph-trig-a")
                    .style(TypedStyle::new().width_px(80.0).height_px(32.0)),
            )
            .child(Text("A"));
        let trig_b = hi_b
            .bind_trigger(
                nativeview_view::Node::new()
                    .test_id("morph-trig-b")
                    .style(TypedStyle::new().width_px(80.0).height_px(32.0)),
            )
            .child(Text("B"));
        let trig_c = hi_c
            .bind_trigger(
                nativeview_view::Node::new()
                    .test_id("morph-trig-c")
                    .style(TypedStyle::new().width_px(80.0).height_px(32.0)),
            )
            .child(Text("C"));
        AnyView::new(
            nativeview_view::Node::new()
                .style(TypedStyle::row().gap(100.0).width_px(500.0).height_px(60.0))
                .child(trig_a)
                .child(trig_b)
                .child(trig_c),
        )
    });
    let mut skia = SkiaBackend::with_layout_and_text_engine(
        TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        EngineViewport {
            width: 500.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();
    // Deliver layout rects so HoverIntentControllers know their trigger rects (dx = -180).
    let mut layout_ev = EventBatchBuf::new();
    skia.push_changed_layout_events(
        surface.store(),
        surface.last_changes(),
        SurfaceId::ROOT,
        TimestampUs(10),
        &mut layout_ev,
    );
    surface.dispatch_events(layout_ev.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();

    let trig_a = surface.store().find_by_test_id("morph-trig-a").unwrap();
    let trig_b = surface.store().find_by_test_id("morph-trig-b").unwrap();
    let trig_c = surface.store().find_by_test_id("morph-trig-c").unwrap();
    let mut ev_a = EventBatchBuf::new();
    ev_a.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        trig_a,
        TimestampUs(100),
        InteractionEvent::PointerEnter,
        20.0,
        16.0,
    ));
    surface.dispatch_events(ev_a.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();

    // Warm handoff A -> B produces non-zero morph_delta (-180, 0) on B!
    let mut ev_b = EventBatchBuf::new();
    ev_b.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        trig_b,
        TimestampUs(150),
        InteractionEvent::PointerEnter,
        200.0,
        16.0,
    ));
    surface.dispatch_events(ev_b.as_validated());
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();

    let open_b = open_b_slot.get().unwrap();
    let hi_b = hi_b_slot.get().unwrap();
    assert!(surface.run_in_runtime(|| hi_b.is_instant()));
    let delta = surface.run_in_runtime(|| hi_b.morph_delta());
    assert!(
        delta.is_some_and(|(dx, dy)| (dx + 180.0).abs() < 1.0 && dy.abs() < 1.0),
        "warm handoff A -> B must compute (-180, 0) morph_delta, got {delta:?}"
    );

    // P3-1: Warm handoff B -> C fires B's `peer_close` -> `on_open_change(false)` MUST observe
    // `hi_b.morph_delta() == None` eagerly BEFORE the reactive FlushMode::Manual commit!
    let mut ev_c = EventBatchBuf::new();
    ev_c.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        trig_c,
        TimestampUs(200),
        InteractionEvent::PointerEnter,
        380.0,
        16.0,
    ));
    surface.dispatch_events(ev_c.as_validated());
    assert_eq!(
        delta_seen_during_peer_close.get(),
        Some(None),
        "peer_close must clear morph_delta BEFORE invoking set_open(false)"
    );
    frame += 1;
    surface.commit_to(FrameId(frame), &mut skia).unwrap();
    assert!(!surface.run_in_runtime(|| open_b.get()));
    assert_eq!(surface.run_in_runtime(|| hi_b.morph_delta()), None);
}
