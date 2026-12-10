//! Criterion benchmarks for the runtime's one input funnel (`SurfaceRuntime::dispatch_events`):
//! - `input_dispatch/keys_64`: 64 plain key downs (no pointer norm, no close request).
//! - `input_dispatch/pointer_moves_64`: 64 captured pointer moves whose capture-owner norm is
//!   resolved against the laid-out scene.
//! - `input_dispatch/escape_close_request`: one unconsumed `Escape` routed to the topmost open
//!   overlay as a target-only `close`.
//! - `input_dispatch/raw_pointer_hover_64`: 64 untargeted `RAW_POINTER` mouse moves hit-tested,
//!   tracked (`:hover`, enter / leave) and resolved by the core (stage 0).
//! - `input_dispatch/raw_pointer_capture_drag_64`: a raw mouse down on a capturing node, 62 moves
//!   routed to the capture owner and the up releasing it.
//! - `input_dispatch/raw_pointer_10_touch_cycle`: 10 touches down → move → up through the
//!   `PointerTable` (implicit / declarative capture, `isPrimary`).
//!
//! Every case asserts 0 heap allocations per warm dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, EventSet, FocusMove, FrameId, InteractionEvent,
        NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, SurfaceId, TimestampUs, ValidatedEvent,
        ValidatedEvents,
    };
    use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds};
    use nativeview_engine::{AppFrame, RuntimeApp, Viewport};
    use nativeview_layout::FocusTraverseFlags;
    use nativeview_shortcuts::{
        install_shortcuts_runtime, ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings,
        ShortcutSpec, Shortcuts,
    };
    use nativeview_store::wire::WireEncoder;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        register_core_tables, FlexDirection, Interaction, Layout, Overlay, OverlayFlags,
        OverlayLayer, PointerCaptureMode,
    };
    use nativeview_test_support::count_allocs;
    use nativeview_tv::{SpatialFocusPolicy, TvRuntimeInput};
    use nv_runtime::{RuntimeBuilder, RuntimeInputCtx, SurfaceRuntime};

    const TRACK: NodeId = NodeId::new(2, 0);
    const THUMB: NodeId = NodeId::new(3, 0);
    const DIALOG: NodeId = NodeId::new(4, 0);

    struct BenchApp {
        frame: Option<Vec<u8>>,
        buf: Vec<u8>,
        close_request: bool,
    }

    impl RuntimeApp for BenchApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            match self.frame.take() {
                Some(frame) => {
                    self.buf = frame;
                    AppFrame::Wire(&self.buf)
                }
                None => AppFrame::Clean,
            }
        }

        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            self.close_request = events.iter().any(|ev| ev.is_close_request_key_down());
            black_box(events.len());
            false
        }

        fn take_close_request(&mut self) -> bool {
            std::mem::take(&mut self.close_request)
        }
    }

    fn keyframe(modal: bool) -> Vec<u8> {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        for (id, w, h) in [(TRACK, 200.0, 40.0), (THUMB, 20.0, 20.0), (DIALOG, 300.0, 200.0)] {
            let _ = tx.create_at(id);
            tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h));
        }
        tx.edit::<Interaction>(TRACK)
            .listeners(EventSet::one(InteractionEvent::PointerDown).with(InteractionEvent::PointerMove))
            .capture_mode(PointerCaptureMode::OnPrimaryDown);
        if modal {
            tx.edit::<Overlay>(DIALOG)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        } else {
            tx.edit::<Interaction>(DIALOG).listeners(
                EventSet::one(InteractionEvent::PointerEnter)
                    .with(InteractionEvent::PointerLeave)
                    .with(InteractionEvent::PointerDown)
                    .with(InteractionEvent::PointerUp),
            );
        }
        tx.set_children(TRACK, &[THUMB]);
        tx.set_children(NodeId::ROOT, &[TRACK, DIALOG]);
        tx.commit_into(&mut changes);
        let mut out = Vec::new();
        WireEncoder::default().encode(&store, &changes, &mut out);
        out
    }

    fn runtime() -> SurfaceRuntime {
        runtime_with(true)
    }

    fn runtime_with(modal: bool) -> SurfaceRuntime {
        register_core_tables();
        let app = BenchApp { frame: Some(keyframe(modal)), buf: Vec::new(), close_request: false };
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
            .app(Box::new(app))
            .build();
        let _ = rt.tick(0.0).expect("layout tick");
        rt
    }

    fn case(c: &mut Criterion, rt: &mut SurfaceRuntime, name: &str, batch: &EventBatchBuf) {
        let _ = rt.dispatch_events(batch.as_validated());
        let (_, allocs) = count_allocs(|| {
            for _ in 0..100 {
                black_box(rt.dispatch_events(batch.as_validated()).expect("dispatch"));
            }
        });
        assert_eq!(allocs, 0, "{name}: warm dispatch must not allocate");
        c.bench_function(&format!("input_dispatch/{name}"), |b| {
            b.iter(|| black_box(rt.dispatch_events(batch.as_validated()).expect("dispatch")));
        });
    }

    fn bench_input_dispatch(c: &mut Criterion) {
        let mut rt = runtime();
        let ts = TimestampUs(1);
        let mut keys = EventBatchBuf::new();
        for _ in 0..64 {
            keys.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: ts, key: "a", code: "KeyA", flags: EventFlags::EMPTY, key_code: 65 });
        }
        case(c, &mut rt, "keys_64", &keys);

        let mut moves = EventBatchBuf::new();
        for i in 0..64 {
            moves.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::CAPTURE, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, THUMB, ts, InteractionEvent::PointerMove, i as f32 * 3.0, 20.0) });
        }
        case(c, &mut rt, "pointer_moves_64", &moves);

        // Rank 5 P5a: untargeted raw samples resolved by the core (no modal: the scene is live).
        let mut rt_raw = runtime_with(false);
        let raw = |buf: &mut EventBatchBuf, kind, ty, id, x: f32, y: f32, buttons| {
            buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: ts, event: kind, x, y, pointer_id: id, buttons, pointer_type: ty, flags: EventFlags::EMPTY });
        };
        // TRACK spans y 0..40, DIALOG y 40..240: the hover path crosses between them.
        let mut hover = EventBatchBuf::new();
        for i in 0..64 {
            raw(&mut hover, InteractionEvent::PointerMove, NV_POINTER_TYPE_MOUSE, 1, 10.0, (i % 16) as f32 * 6.0, 0);
        }
        case(c, &mut rt_raw, "raw_pointer_hover_64", &hover);

        let mut drag = EventBatchBuf::new();
        raw(&mut drag, InteractionEvent::PointerDown, NV_POINTER_TYPE_MOUSE, 1, 10.0, 10.0, 1);
        for i in 0..62 {
            raw(&mut drag, InteractionEvent::PointerMove, NV_POINTER_TYPE_MOUSE, 1, 10.0 + i as f32, 10.0 + i as f32, 1);
        }
        raw(&mut drag, InteractionEvent::PointerUp, NV_POINTER_TYPE_MOUSE, 1, 80.0, 80.0, 0);
        let outcome = rt_raw.dispatch_events_with_outcome(drag.as_validated()).expect("drag pre-check");
        assert!(
            outcome.pointer.contains(nativeview_layout::PointerOutcomeFlags::CLAIMED),
            "raw_pointer_capture_drag_64 must actually capture: {:?}",
            outcome.pointer
        );
        case(c, &mut rt_raw, "raw_pointer_capture_drag_64", &drag);

        let mut touches = EventBatchBuf::new();
        for id in 0..10u32 {
            raw(&mut touches, InteractionEvent::PointerDown, NV_POINTER_TYPE_TOUCH, id + 2, 10.0 + id as f32 * 20.0, 20.0 + (id % 2) as f32 * 60.0, 1);
        }
        for id in 0..10u32 {
            raw(&mut touches, InteractionEvent::PointerMove, NV_POINTER_TYPE_TOUCH, id + 2, 15.0 + id as f32 * 20.0, 25.0 + (id % 2) as f32 * 60.0, 1);
        }
        for id in 0..10u32 {
            raw(&mut touches, InteractionEvent::PointerUp, NV_POINTER_TYPE_TOUCH, id + 2, 15.0 + id as f32 * 20.0, 25.0 + (id % 2) as f32 * 60.0, 0);
        }
        let outcome = rt_raw.dispatch_events_with_outcome(touches.as_validated()).expect("touch pre-check");
        assert!(
            !outcome.pointer.contains(nativeview_layout::PointerOutcomeFlags::REFUSED),
            "10 touches fit the PointerTable: {:?}",
            outcome.pointer
        );
        case(c, &mut rt_raw, "raw_pointer_10_touch_cycle", &touches);

        let mut escape = EventBatchBuf::new();
        escape.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: ts, key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });
        case(c, &mut rt, "escape_close_request", &escape);

        // O(1) non-matching mask fast-path: PointerDown interceptor skipped on 64 KeyDown events.
        struct NoopPointer;
        impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for NoopPointer {
            fn intercept(&mut self, _: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
                Disposition::PassThrough
            }
        }
        let mut rt_mask = runtime();
        let ptr_mask = InputKinds::from_raw(1 << InteractionEvent::PointerDown as u32);
        rt_mask
            .add_input_interceptor(ptr_mask, Box::new(NoopPointer))
            .expect("add pointer interceptor");
        case(c, &mut rt_mask, "non_matching_mask_fast_path", &keys);

        // ShortcutsRuntimeInterceptor pass-through with prevent_default = true.
        let mut sc_store = NodeStore::new();
        let mut sc_changes = ChangeSet::default();
        {
            let mut tx = sc_store.tx();
            let provider = tx.create();
            tx.set_children(NodeId::ROOT, &[provider]);
            tx.edit::<Shortcuts>(provider).bindings(Some(&ShortcutBindings::new(vec![
                ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
                    .allow_in_text_input()
                    .pack(),
            ])));
            tx.commit_into(&mut sc_changes);
        }
        struct DirectBenchApp {
            store: NodeStore,
            changes: ChangeSet,
            dirty: bool,
            key_outcome: nativeview_abi::KeyOutcome,
        }
        impl RuntimeApp for DirectBenchApp {
            fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
                if !std::mem::take(&mut self.dirty) {
                    return AppFrame::Clean;
                }
                AppFrame::Direct { changes: &self.changes }
            }
            fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
                self.key_outcome = if events.is_empty() { nativeview_abi::KeyOutcome::Consumed } else { nativeview_abi::KeyOutcome::Unconsumed };
                black_box(events.len());
                false
            }
            fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
                std::mem::take(&mut self.key_outcome)
            }
            fn direct_store(&self) -> Option<&NodeStore> {
                Some(&self.store)
            }
            fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
                Some(&mut self.store)
            }
        }
        let mut rt_sc = RuntimeBuilder::new()
            .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
            .app(Box::new(DirectBenchApp {
                store: sc_store,
                changes: sc_changes,
                dirty: true,
                key_outcome: nativeview_abi::KeyOutcome::Consumed,
            }))
            .build();
        let _ = install_shortcuts_runtime(&mut rt_sc, PlatformKeyStyle::Apple)
            .expect("install shortcuts");
        let _ = rt_sc.tick(0.0).expect("shortcuts tick");
        let mut cmd_k = EventBatchBuf::new();
        cmd_k.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: ts, key: "k", code: "KeyK", flags: EventFlags::MOD_META, key_code: 75 });
        assert_eq!(
            rt_sc
                .dispatch_events_with_outcome(cmd_k.as_validated())
                .expect("shortcuts pre-check")
                .disposition,
            nv_runtime::Disposition::ConsumedPreventDefault,
            "shortcuts_pass_through bench must actually match and request prevent_default"
        );
        case(c, &mut rt_sc, "shortcuts_pass_through", &cmd_k);

        // TvRuntimeInput + SpatialFocusPolicy D-pad consumption + focus_traverse benchmarks.
        let build_grid = |spatial: bool| -> (SurfaceRuntime, NodeId) {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let first = {
                let mut tx = store.tx();
                let mut rows = Vec::new();
                let mut first = NodeId::NULL;
                for _ in 0..4 {
                    let row = tx.create();
                    tx.edit::<Layout>(row)
                        .flex_direction(FlexDirection::Row)
                        .width(Length::points(480.0))
                        .height(Length::points(60.0));
                    let mut cols = Vec::new();
                    for _ in 0..4 {
                        let cell = tx.create();
                        if first.is_null() {
                            first = cell;
                        }
                        tx.edit::<Layout>(cell)
                            .width(Length::points(100.0))
                            .height(Length::points(48.0));
                        tx.edit::<Interaction>(cell)
                            .focusable(true)
                            .listeners(EventSet::one(InteractionEvent::Press));
                        cols.push(cell);
                    }
                    tx.set_children(row, &cols);
                    rows.push(row);
                }
                tx.set_children(NodeId::ROOT, &rows);
                tx.commit_into(&mut changes);
                first
            };
            let mut builder = RuntimeBuilder::new()
                .viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 })
                .app(Box::new(DirectBenchApp {
                    store,
                    changes,
                    dirty: true,
                    key_outcome: nativeview_abi::KeyOutcome::Consumed,
                }));
            if spatial {
                builder = builder.focus_traversal_policy(Box::new(SpatialFocusPolicy::new()));
            }
            let mut rt = builder.build();
            let _ = rt.tick(0.0).expect("grid tick");
            (rt, first)
        };

        let (mut rt_tv, first_tv) = build_grid(true);
        let _ = TvRuntimeInput::install(&mut rt_tv, |_| true).expect("install tv");
        let mut focus_init = EventBatchBuf::new();
        focus_init.push_focus_with_flags(SurfaceId::ROOT, first_tv, ts, EventFlags::FOCUS_VISIBLE);
        let _ = rt_tv
            .dispatch_events_with_outcome(focus_init.as_validated())
            .expect("focus init");
        let mut dpad_right = EventBatchBuf::new();
        dpad_right.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: first_tv, timestamp: ts, key: "ArrowRight", code: "ArrowRight", flags: EventFlags::EMPTY, key_code: 39 });
        let mut dpad_left = EventBatchBuf::new();
        dpad_left.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: first_tv, timestamp: ts, key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::EMPTY, key_code: 37 });
        let out_r = rt_tv
            .dispatch_events_with_outcome(dpad_right.as_validated())
            .expect("tv right pre-check");
        assert_eq!(out_r.disposition, nv_runtime::Disposition::ConsumedPreventDefault);
        let moved_to = rt_tv.focused_node().expect("focused after right");
        assert_ne!(moved_to, Some(first_tv), "tv_dpad_consume bench must actually move focus");
        let _ = rt_tv
            .dispatch_events_with_outcome(dpad_left.as_validated())
            .expect("tv left pre-check");
        assert_eq!(rt_tv.focused_node().expect("focused after left"), Some(first_tv));
        let mut dpad_pair = EventBatchBuf::new();
        dpad_pair.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: first_tv, timestamp: ts, key: "ArrowRight", code: "ArrowRight", flags: EventFlags::EMPTY, key_code: 39 });
        dpad_pair.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: first_tv, timestamp: ts, key: "ArrowLeft", code: "ArrowLeft", flags: EventFlags::EMPTY, key_code: 37 });
        case(c, &mut rt_tv, "tv_dpad_consume", &dpad_pair);

        let (mut rt_tab, first_tab) = build_grid(false);
        let _ = rt_tab
            .traverse_focus(Some(first_tab), FocusMove::Next, FocusTraverseFlags::NONE)
            .expect("tab warmup");
        let (_, tab_allocs) = count_allocs(|| {
            for _ in 0..100 {
                black_box(
                    rt_tab
                        .traverse_focus(Some(first_tab), FocusMove::Next, FocusTraverseFlags::NONE)
                        .expect("tab traverse"),
                );
            }
        });
        assert_eq!(tab_allocs, 0, "focus_traverse/tab_order_policy must not allocate");
        c.bench_function("focus_traverse/tab_order_policy", |b| {
            b.iter(|| {
                black_box(
                    rt_tab
                        .traverse_focus(Some(first_tab), FocusMove::Next, FocusTraverseFlags::NONE)
                        .expect("tab traverse"),
                )
            });
        });

        let (mut rt_sp, first_sp) = build_grid(true);
        let _ = rt_sp
            .traverse_focus(Some(first_sp), FocusMove::Right, FocusTraverseFlags::NONE)
            .expect("spatial warmup");
        let (_, sp_allocs) = count_allocs(|| {
            for _ in 0..100 {
                black_box(
                    rt_sp
                        .traverse_focus(Some(first_sp), FocusMove::Right, FocusTraverseFlags::NONE)
                        .expect("spatial traverse"),
                );
            }
        });
        assert_eq!(sp_allocs, 0, "focus_traverse/spatial_focus_policy must not allocate");
        c.bench_function("focus_traverse/spatial_focus_policy", |b| {
            b.iter(|| {
                black_box(
                    rt_sp
                        .traverse_focus(Some(first_sp), FocusMove::Right, FocusTraverseFlags::NONE)
                        .expect("spatial traverse"),
                )
            });
        });
    }

    criterion_group!(benches, bench_input_dispatch);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
