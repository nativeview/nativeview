use super::*;

#[test]
fn measure_surface_dry_run_ideal_validation_and_layout_interface_delegation() {
    let api = get_api();
    let h = create_handle(&api, 400.0, 300.0);
    let (_, _, _, frame) = build_card_tree(220.0, 80.0, "Hello Measure");

    // SAFETY: Owner thread, valid pointers & handles.
    unsafe {
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame)), OK);

        let mut before = NvSceneView::default();
        assert_eq!((api.scene_acquire)(h, &mut before), OK);
        let before_frame_id = before.frame_id;
        let before_root_rect = *before.rects.add(1);
        let before_card_rect = *before.rects.add(2);
        let mut busy_out = NvSurfaceMeasure::default();
        let tight = NvSizeConstraints {
            min_w: 100.0,
            min_h: 30.0,
            max_w: 150.0,
            max_h: 60.0,
        };
        assert_eq!(
            (api.measure_surface)(h, &tight, NV_MEASURE_FLAG_DRY_RUN, &mut busy_out),
            BUSY
        );
        assert_eq!((api.scene_release)(h), OK);

        // 1. Constrained DRY_RUN returns bounded size and leaves committed scene untouched.
        let mut constrained = NvSurfaceMeasure::default();
        assert_eq!(
            (api.measure_surface)(h, &tight, NV_MEASURE_FLAG_DRY_RUN, &mut constrained),
            OK
        );
        assert!(
            (100.0..=150.0).contains(&constrained.width)
                && (30.0..=60.0).contains(&constrained.height),
            "constrained measure must respect bounds: {constrained:?}"
        );

        let mut after = NvSceneView::default();
        assert_eq!((api.scene_acquire)(h, &mut after), OK);
        assert_eq!(after.frame_id, before_frame_id);
        assert_eq!(*after.rects.add(1), before_root_rect);
        assert_eq!(*after.rects.add(2), before_card_rect);
        assert_eq!((api.scene_release)(h), OK);

        // 2. IDEAL ignores tight max bounds and returns unconstrained intrinsic dimensions.
        let mut ideal = NvSurfaceMeasure::default();
        assert_eq!(
            (api.measure_surface)(
                h,
                &tight,
                NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL,
                &mut ideal,
            ),
            OK
        );
        assert_eq!((ideal.width, ideal.height), (220.0, 80.0));

        // 3. Invalid flags, null pointers, NaN, and inverted min > max return `InvalidArg`.
        assert_eq!((api.measure_surface)(h, std::ptr::null(), 0, &mut ideal), INVALID);
        assert_eq!((api.measure_surface)(h, &tight, 0, std::ptr::null_mut()), INVALID);
        assert_eq!((api.measure_surface)(h, &tight, 1 << 5, &mut ideal), INVALID);
        let bad_nan = NvSizeConstraints {
            min_w: f32::NAN,
            min_h: 0.0,
            max_w: 100.0,
            max_h: 100.0,
        };
        let bad_inv = NvSizeConstraints {
            min_w: 200.0,
            min_h: 0.0,
            max_w: 100.0,
            max_h: 100.0,
        };
        assert_eq!((api.measure_surface)(h, &bad_nan, 0, &mut ideal), INVALID);
        assert_eq!((api.measure_surface)(h, &bad_inv, 0, &mut ideal), INVALID);

        // 4. App providing `NV_IFACE_LAYOUT = 2` delegates `measure_surface`.
        assert_eq!((api.attach_app_interface)(h, Some(layout_app_get_interface)), OK);
        let loose = NvSizeConstraints::loose(500.0, 500.0);
        let mut delegated = NvSurfaceMeasure::default();
        assert_eq!(
            (api.measure_surface)(h, &loose, NV_MEASURE_FLAG_DRY_RUN, &mut delegated),
            OK
        );
        assert_eq!((delegated.width, delegated.height), (333.0, 77.0));
        assert!(delegated.first_baseline.is_nan() && delegated.last_baseline.is_nan());

        (api.destroy)(h);
    }
}

#[test]
fn intrinsic_size_invalidated_fires_only_on_layout_changes_and_drains_cleanly() {
    static HITS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn on_invalidated(ctx: *mut c_void) {
        // SAFETY: `ctx` points to static `HITS`.
        unsafe { (*ctx.cast::<AtomicUsize>()).fetch_add(1, Ordering::Release) };
    }
    HITS.store(0, Ordering::Release);

    let api = get_api();
    let h = create_handle(&api, 400.0, 300.0);
    let (mut src, card, label, frame1) = build_card_tree(200.0, 80.0, "Initial");
    let mut enc = WireEncoder::default();
    let mut dummy = Vec::new();
    enc.encode_full(&src, &mut dummy);

    let encode_delta =
        |src: &mut NodeStore, enc: &mut WireEncoder, f: &dyn Fn(&mut nativeview_store::Transaction<'_>)| {
            let mut ch = ChangeSet::default();
            {
                let mut tx = src.tx();
                f(&mut tx);
                tx.commit_into(&mut ch);
            }
            let mut buf = Vec::new();
            enc.encode(src, &ch, &mut buf);
            buf
        };

    // SAFETY: Valid handle on owner thread.
    unsafe {
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(
                h,
                Some(on_invalidated),
                (&raw const HITS).cast_mut().cast(),
            ),
            OK
        );

        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame1)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 1);

        // Paint-only Visual mutation -> MUST NOT fire!
        let paint_only = encode_delta(&mut src, &mut enc, &|tx| {
            tx.edit::<Visual>(card).background(Rgba::rgb(255, 0, 128));
        });
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&paint_only)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 1);

        // Viewport resize + tick -> MUST NOT fire!
        assert_eq!((api.set_viewport)(h, 640.0, 480.0, 2.0), OK);
        let mut changed = 0u32;
        assert_eq!((api.tick)(h, 0.016, &mut changed), OK);
        assert_eq!(changed, 1);
        assert_eq!(HITS.load(Ordering::Acquire), 1);

        // Layout width change -> fires (2).
        let layout_edit = encode_delta(&mut src, &mut enc, &|tx| {
            tx.edit::<Layout>(card).width(Length::points(260.0));
        });
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&layout_edit)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 2);

        // TextContent edit -> fires (3).
        let text_edit = encode_delta(&mut src, &mut enc, &|tx| {
            tx.edit::<TextContent>(label).text("Longer intrinsic text string");
        });
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&text_edit)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 3);

        // Child create + set_children -> fires (4).
        let child_edit = encode_delta(&mut src, &mut enc, &|tx| {
            let extra = tx.create();
            tx.edit::<Layout>(extra)
                .width(Length::points(40.0))
                .height(Length::points(20.0));
            tx.set_children(card, &[label, extra]);
        });
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&child_edit)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 4);

        // Text measurer swap & layout engine swap -> fire (5, 6).
        let rt = &mut *(h.cast::<SurfaceRuntime>());
        rt.set_text_measurer(Some(Arc::new(HeuristicTextMeasurer)))
            .expect("set_text_measurer");
        assert_eq!(HITS.load(Ordering::Acquire), 5);
        rt.swap_layout_engine(Box::new(TaffyStoreLayout::new()))
            .expect("swap_layout_engine");
        assert_eq!(HITS.load(Ordering::Acquire), 6);

        // Unregister with NULL -> subsequent layout edits MUST NOT fire!
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(h, None, std::ptr::null_mut()),
            OK
        );
        let after_clear = encode_delta(&mut src, &mut enc, &|tx| {
            tx.edit::<Layout>(card).width(Length::points(300.0));
        });
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&after_clear)), OK);
        assert_eq!(HITS.load(Ordering::Acquire), 6);

        // Re-register then destroy -> destroy drains cleanly without firing.
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(
                h,
                Some(on_invalidated),
                (&raw const HITS).cast_mut().cast(),
            ),
            OK
        );
        (api.destroy)(h);
        assert_eq!(HITS.load(Ordering::Acquire), 6);
    }
}


unsafe extern "C" fn unclamped_app_measure(_: *mut c_void, _: NvSizeConstraints) -> NvIntrinsicSize {
    NvIntrinsicSize {
        width: 999.0,
        height: 1.0,
    }
}

static UNCLAMPED_LAYOUT_API: NvLayoutApi = NvLayoutApi {
    measure: unclamped_app_measure,
    hit_test: layout_app_hit_test,
};
unsafe extern "C" fn unclamped_app_get_interface(id: InterfaceId) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const LAYOUT_SURFACE_API).cast(),
        NV_IFACE_LAYOUT => (&raw const UNCLAMPED_LAYOUT_API).cast(),
        _ => std::ptr::null(),
    }
}
unsafe extern "C" fn empty_app_get_interface(id: InterfaceId) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const LAYOUT_SURFACE_API).cast(),
        _ => std::ptr::null(),
    }
}

#[test]
fn measure_surface_baselines_min_max_rewrap_validation_alignment_and_cabi_clamping() {
    let api = get_api();
    let h = create_handle(&api, 400.0, 300.0);

    // 1. Finite CSS flex baseline returned from `measure_surface` (Row container with fixed item).
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row);
        let box_item = tx.create();
        tx.edit::<Layout>(box_item)
            .width(Length::points(80.0))
            .height(Length::points(24.0));
        tx.set_children(NodeId::ROOT, &[box_item]);
        tx.commit_into(&mut ch);
    }
    let mut enc = WireEncoder::default();
    let mut baseline_frame = Vec::new();
    enc.encode(&store, &ch, &mut baseline_frame);

    // SAFETY: Owner thread, valid handles & buffers.
    unsafe {
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&baseline_frame)), OK);
        let loose = NvSizeConstraints::loose(300.0, 200.0);
        let mut m = NvSurfaceMeasure::default();
        assert_eq!((api.measure_surface)(h, &loose, NV_MEASURE_FLAG_DRY_RUN, &mut m), OK);
        assert_eq!((m.width, m.height), (80.0, 24.0));
        assert!(
            m.first_baseline.is_finite() && m.first_baseline > 0.0 && m.first_baseline <= m.height,
            "flex container must expose finite first_baseline, got {m:?}"
        );
    }

    // 2. `0 < min_w < max_w`: row container (`align_items: flex-start`) with `flex_grow: 1,
    //    aspect_ratio: 2.0` child has Pass-1 intrinsic width `0.0 < min_w=120` and MUST re-measure
    //    Pass 2 at `min_w = 120` -> `120x60`!
    let mut ar_store = NodeStore::new();
    let mut ar_ch = ChangeSet::default();
    {
        let mut tx = ar_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .flex_grow(1.0)
            .aspect_ratio(Some(2.0));
        tx.set_children(NodeId::ROOT, &[child]);
        tx.commit_into(&mut ar_ch);
    }
    let mut ar_buf = Vec::new();
    WireEncoder::default().encode(&ar_store, &ar_ch, &mut ar_buf);
    let h_ar = create_handle(&api, 400.0, 300.0);
    // SAFETY: Owner thread, valid handles.
    unsafe {
        assert_eq!((api.submit_nv02)(h_ar, NvBufferSlice::from_slice(&ar_buf)), OK);
        let c = NvSizeConstraints {
            min_w: 120.0,
            min_h: 0.0,
            max_w: 300.0,
            max_h: 300.0,
        };
        let mut m = NvSurfaceMeasure::default();
        assert_eq!((api.measure_surface)(h_ar, &c, NV_MEASURE_FLAG_DRY_RUN, &mut m), OK);
        assert!(
            (m.width - 120.0).abs() <= 1.0 && (m.height - 60.0).abs() <= 1.0,
            "0 < min_w < max_w must re-measure height at min_w=120 -> 60, got {m:?}"
        );

        // 3. Negative min/max, -Inf, NaN, min > max, and misaligned FFI pointers -> `InvalidArg`.
        for bad in [
            NvSizeConstraints { min_w: -1.0, min_h: 0.0, max_w: 100.0, max_h: 100.0 },
            NvSizeConstraints { min_w: 0.0, min_h: -0.5, max_w: 100.0, max_h: 100.0 },
            NvSizeConstraints { min_w: 0.0, min_h: 0.0, max_w: -1.0, max_h: 100.0 },
            NvSizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 100.0, max_h: f32::NEG_INFINITY },
            NvSizeConstraints { min_w: 0.0, min_h: f32::NEG_INFINITY, max_w: 100.0, max_h: 100.0 },
            NvSizeConstraints { min_w: 0.0, min_h: 0.0, max_w: f32::NAN, max_h: 100.0 },
            NvSizeConstraints { min_w: 0.0, min_h: 90.0, max_w: 100.0, max_h: 50.0 },
        ] {
            assert_eq!((api.measure_surface)(h_ar, &bad, NV_MEASURE_FLAG_DRY_RUN, &mut m), INVALID);
        }
        let mut unaligned_storage = [0u8; 64];
        let bad_c_ptr = unaligned_storage.as_ptr().add(1).cast::<NvSizeConstraints>();
        let bad_m_ptr = unaligned_storage.as_mut_ptr().add(1).cast::<NvSurfaceMeasure>();
        let bad_cb_ptr = unaligned_storage.as_ptr().add(1).cast::<NvHostCallbacks>();
        assert_eq!((api.measure_surface)(h_ar, bad_c_ptr, NV_MEASURE_FLAG_DRY_RUN, &mut m), INVALID);
        assert_eq!((api.measure_surface)(h_ar, &c, NV_MEASURE_FLAG_DRY_RUN, bad_m_ptr), INVALID);
        assert_eq!((api.set_host_callbacks)(h_ar, bad_cb_ptr), INVALID);

        // 4. `CAbiAppAdapter::measure_surface` clamps non-IDEAL output to `[min, max]` while
        //    leaving `IDEAL` unconstrained.
        assert_eq!((api.attach_app_interface)(h_ar, Some(unclamped_app_get_interface)), OK);
        let bounded = NvSizeConstraints {
            min_w: 50.0,
            min_h: 20.0,
            max_w: 200.0,
            max_h: 80.0,
        };
        let mut clamped = NvSurfaceMeasure::default();
        assert_eq!(
            (api.measure_surface)(h_ar, &bounded, NV_MEASURE_FLAG_DRY_RUN, &mut clamped),
            OK
        );
        assert_eq!((clamped.width, clamped.height), (200.0, 20.0));
        let mut ideal = NvSurfaceMeasure::default();
        assert_eq!(
            (api.measure_surface)(
                h_ar,
                &bounded,
                NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL,
                &mut ideal,
            ),
            OK
        );
        assert_eq!((ideal.width, ideal.height), (999.0, 1.0));

        (api.destroy)(h_ar);
        (api.destroy)(h);
    }

    // 5. `TaffyStoreLayout::measure_root` purity:
    //    - Calling `measure_root` BEFORE first `compute_layout` leaves engine dirty (`true`).
    //    - Calling `measure_root` AFTER `compute_layout` with varying constraints & `IDEAL`
    //      leaves committed rects untouched AND next `compute_layout` returns `false`!
    let (card_store, card, _, _) = build_card_tree(220.0, 80.0, "Taffy Purity");
    let mut taffy = TaffyStoreLayout::new();
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let pre = taffy.measure_root(
        &card_store,
        NodeId::ROOT,
        SizeConstraints::loose(300.0, 300.0),
        false,
    );
    assert_eq!((pre.width, pre.height), (220.0, 80.0));
    assert!(
        taffy.compute_layout(&card_store, NodeId::ROOT, vp),
        "measure_root before first compute_layout must leave layout dirty"
    );
    let committed_root = taffy.layout_of(NodeId::ROOT);
    let committed_card = taffy.layout_of(card);

    let _ = taffy.measure_root(
        &card_store,
        NodeId::ROOT,
        SizeConstraints { min_w: 100.0, min_h: 30.0, max_w: 150.0, max_h: 60.0 },
        false,
    );
    let _ = taffy.measure_root(
        &card_store,
        NodeId::ROOT,
        SizeConstraints::loose(50.0, 50.0),
        true,
    );
    assert_eq!(taffy.layout_of(NodeId::ROOT), committed_root);
    assert_eq!(taffy.layout_of(card), committed_card);
    assert!(
        !taffy.compute_layout(&card_store, NodeId::ROOT, vp),
        "measure_root must NOT bust Taffy clean-frame caching"
    );

    // 6. Store mutation without `sync_changes` AND two-store `measure_root` must NEVER return
    //    stale cached `SurfaceMeasure` or bleed `committed_inherit` across stores.
    let mut mut_store = card_store;
    let mut mut_ch = ChangeSet::default();
    {
        let mut tx = mut_store.tx();
        tx.edit::<Layout>(card)
            .width(Length::points(180.0))
            .height(Length::points(55.0));
        tx.commit_into(&mut mut_ch);
    }
    let updated = taffy.measure_root(
        &mut_store,
        NodeId::ROOT,
        SizeConstraints::loose(300.0, 300.0),
        false,
    );
    assert_eq!(
        (updated.width, updated.height),
        (180.0, 55.0),
        "mutating NodeStore must invalidate DryRunScratch even before sync_changes"
    );
    let (other_store, _, _, _) = build_card_tree(90.0, 40.0, "Store B");
    let other_m = taffy.measure_root(
        &other_store,
        NodeId::ROOT,
        SizeConstraints::loose(300.0, 300.0),
        false,
    );
    assert_eq!(
        (other_m.width, other_m.height),
        (90.0, 40.0),
        "measuring a distinct NodeStore must not reuse prior store's committed_inherit"
    );
}

#[test]
fn intrinsic_size_reentrant_unregister_and_detach_pair_empty_app_invalidations() {
    struct ReentrantState {
        api: NvRuntimeApi,
        handle: NvRuntimeHandle,
        hits: AtomicUsize,
        unregister_rc: std::sync::atomic::AtomicI32,
    }
    unsafe extern "C" fn reentrant_cb(ctx: *mut c_void) {
        // SAFETY: `ctx` points to live `ReentrantState` on owner thread.
        let s = unsafe { &*ctx.cast::<ReentrantState>() };
        s.hits.fetch_add(1, Ordering::AcqRel);
        // Re-entrantly unregister from INSIDE the callback -> MUST NOT deadlock!
        // SAFETY: Valid handle on owner thread.
        let rc = unsafe {
            (s.api.set_intrinsic_size_invalidated_callback)(s.handle, None, std::ptr::null_mut())
        };
        s.unregister_rc.store(rc, Ordering::Release);
    }

    let api = get_api();
    let h = create_handle(&api, 400.0, 300.0);
    let state = Box::new(ReentrantState {
        api,
        handle: h,
        hits: AtomicUsize::new(0),
        unregister_rc: std::sync::atomic::AtomicI32::new(-1),
    });
    let (_, _, _, frame) = build_card_tree(200.0, 80.0, "Reentrant");

    // SAFETY: Owner thread, valid handles.
    unsafe {
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(
                h,
                Some(reentrant_cb),
                (&*state as *const ReentrantState).cast_mut().cast(),
            ),
            OK
        );
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame)), OK);
        assert_eq!(state.hits.load(Ordering::Acquire), 1);
        assert_eq!(state.unregister_rc.load(Ordering::Acquire), OK);

        // Subsequent layout change must NOT fire after re-entrant unregister.
        let (_, _, _, frame2) = build_card_tree(250.0, 90.0, "AfterUnreg");
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame2)), OK);
        assert_eq!(state.hits.load(Ordering::Acquire), 1);

        // Now install a counting callback and verify invalidation on empty-app attach, detach, and pair_disconnect.
        let hits = Box::new(AtomicUsize::new(0));
        unsafe extern "C" fn count_cb(ctx: *mut c_void) {
            // SAFETY: `ctx` points to live `AtomicUsize`.
            unsafe { (*ctx.cast::<AtomicUsize>()).fetch_add(1, Ordering::AcqRel) };
        }
        assert_eq!(
            (api.set_intrinsic_size_invalidated_callback)(
                h,
                Some(count_cb),
                (&*hits as *const AtomicUsize).cast_mut().cast(),
            ),
            OK
        );

        // Attaching an empty app over a non-empty scene invalidates intrinsic size.
        assert_eq!((api.attach_app_interface)(h, Some(empty_app_get_interface)), OK);
        assert!(
            hits.load(Ordering::Acquire) >= 1,
            "attaching empty app over non-empty scene must fire intrinsic invalidation"
        );

        // Detaching when NO app is attached must preserve a `submit_nv02` scene (no wipe/invalidation).
        assert_eq!((api.attach_app_interface)(h, None), OK);
        assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame)), OK);
        let before_noop_detach = hits.load(Ordering::Acquire);
        assert_eq!((api.attach_app_interface)(h, None), OK);
        assert_eq!(hits.load(Ordering::Acquire), before_noop_detach);

        // Attaching a non-empty app, rendering a frame, and then detaching MUST fire invalidation.
        struct CardApp {
            buf: Vec<u8>,
            sent: bool,
        }
        unsafe extern "C" fn card_app_create(_: SurfaceId) -> *mut c_void {
            let (_, _, _, buf) = build_card_tree(160.0, 44.0, "AppCard");
            Box::into_raw(Box::new(CardApp { buf, sent: false })).cast()
        }
        unsafe extern "C" fn card_app_destroy(p: *mut c_void) {
            if !p.is_null() {
                // SAFETY: Allocated by `card_app_create`.
                drop(unsafe { Box::from_raw(p.cast::<CardApp>()) });
            }
        }
        unsafe extern "C" fn card_app_render(p: *mut c_void, _: FrameId) -> NvBufferSlice {
            // SAFETY: Valid `CardApp` owned by runtime.
            let app = unsafe { &mut *p.cast::<CardApp>() };
            if app.sent {
                NvBufferSlice::EMPTY
            } else {
                app.sent = true;
                NvBufferSlice::from_slice(&app.buf)
            }
        }
        static CARD_SURFACE_API: NvSurfaceApi = NvSurfaceApi {
            create: card_app_create,
            destroy: card_app_destroy,
            render: card_app_render,
            dispatch_events: layout_app_dispatch,
            poll_work: None,
            set_wake_callback: None,
        };
        unsafe extern "C" fn card_app_get_interface(id: InterfaceId) -> *const c_void {
            match id {
                NV_IFACE_SURFACE => (&raw const CARD_SURFACE_API).cast(),
                _ => std::ptr::null(),
            }
        }
        assert_eq!((api.attach_app_interface)(h, Some(card_app_get_interface)), OK);
        let mut changed = 0u32;
        assert_eq!((api.tick)(h, 1.0 / 60.0, &mut changed), OK);
        assert_eq!(changed, 1);
        let before_detach = hits.load(Ordering::Acquire);
        assert_eq!((api.attach_app_interface)(h, None), OK);
        assert!(
            hits.load(Ordering::Acquire) > before_detach,
            "detaching a live app over a non-empty scene must fire intrinsic invalidation"
        );

        #[cfg(feature = "wire")]
        {
            assert_eq!((api.submit_nv02)(h, NvBufferSlice::from_slice(&frame)), OK);
            let before_pair = hits.load(Ordering::Acquire);
            let uri = NvStrSlice::from_str("ws://127.0.0.1:9/nativeview-wire");
            let tok = NvStrSlice::from_str("tok");
            assert_eq!((api.pair_connect)(h, uri, tok), OK);
            assert!(
                hits.load(Ordering::Acquire) > before_pair,
                "pair_connect replacing non-empty scene must fire intrinsic invalidation"
            );
            assert_eq!((api.pair_disconnect)(h), OK);
        }

        assert_eq!((api.set_intrinsic_size_invalidated_callback)(h, None, std::ptr::null_mut()), OK);
        (api.destroy)(h);
    }
}
