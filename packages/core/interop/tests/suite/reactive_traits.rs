//! ReactiveTraitStore, lexical TraitScopeContext, window inset dispatch, and CountingAlloc
//! 0-allocation proofs for `nativeview-interop`'s opt-in `reactive` feature.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    NvHostEventBatchBuilder, NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_REDUCED_MOTION,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS,
    NV_KEYBOARD_INSET_FLAG_VISIBLE, SERVICE_WINDOW,
};
use nativeview_interop::traits::{
    dispatch_window_events, provide_root_trait_store, use_environment, use_trait,
    use_trait_store, use_trait_with_source, ColorScheme, ContainerSize, KeyboardInsets,
    ReactiveTraitStore, ReducedMotion, SafeAreaInsets, SizeClass, TraitOverrides, TraitScopeContext,
    ViewportOrientation,
    TraitStore,
};
use nativeview_reactive::{
    create_child_scope, create_effect, create_effect_in_scope, flush, in_scope, provide_context,
    FlushMode, LocalSignal, ReactiveRuntime, ScopeId,
};
use nativeview_test_support::measure_allocs;

#[test]
fn reactive_trait_store_breakpoint_reactivity_and_lexical_scopes() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = ReactiveTraitStore::new_root(TraitStore::default());
        provide_root_trait_store(store.clone());
        assert!(use_trait_store().is_some());

        let size_class_runs = Rc::new(Cell::new(0usize));
        let container_runs = Rc::new(Cell::new(0usize));
        let color_runs = Rc::new(Cell::new(0usize));

        let sc_r = Rc::clone(&size_class_runs);
        create_effect(move || {
            let _ = use_trait::<SizeClass>();
            sc_r.set(sc_r.get() + 1);
        });

        let cs_r = Rc::clone(&container_runs);
        create_effect(move || {
            let _ = use_trait::<ContainerSize>();
            cs_r.set(cs_r.get() + 1);
        });

        let col_r = Rc::clone(&color_runs);
        create_effect(move || {
            let _ = use_trait::<ColorScheme>();
            col_r.set(col_r.get() + 1);
        });

        // Initial viewport inside Compact (< 600).
        store.update_viewport(400.0, 800.0);
        let sc_after_init = size_class_runs.get();
        let cs_after_init = container_runs.get();
        let col_after_init = color_runs.get();

        // 1px drag within the SAME Compact breakpoint: ContainerSize updates, SizeClass & ColorScheme do NOT!
        let mask = store.update_viewport(401.0, 800.0);
        assert!(!mask.size_class_changed);
        assert!(mask.container_size_changed);
        assert_eq!(size_class_runs.get(), sc_after_init);
        assert_eq!(container_runs.get(), cs_after_init + 1);
        assert_eq!(color_runs.get(), col_after_init);

        // Cross into Regular (>= 600) + Landscape: SizeClass and Orientation change!
        let mask2 = store.update_viewport(900.0, 500.0);
        assert!(mask2.size_class_changed);
        assert!(mask2.orientation_changed);
        assert_eq!(size_class_runs.get(), sc_after_init + 1);
        assert_eq!(
            use_trait::<ViewportOrientation>(),
            ViewportOrientation::Landscape
        );

        // Lexical TraitScopeContext override shadows ColorScheme ONLY in child scope!
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let child_scheme = Rc::new(Cell::new(ColorScheme::Light));
        let cs_out = Rc::clone(&child_scheme);

        in_scope(child, || {
            let parent_ctx =
                nativeview_reactive::try_use_context::<TraitScopeContext>().unwrap_or_default();
            let layer = LocalSignal::new(TraitOverrides::single::<ColorScheme>(ColorScheme::Dark));
            provide_context(parent_ctx.with_layer(layer));

            create_effect_in_scope(child, move || {
                let (val, from_override) = use_trait_with_source::<ColorScheme>();
                assert!(from_override);
                cs_out.set(val);
            });
            assert_eq!(use_environment().get::<ColorScheme>(), ColorScheme::Dark);
        });
        assert_eq!(child_scheme.get(), ColorScheme::Dark);
        assert_eq!(use_trait::<ColorScheme>(), ColorScheme::Light);
    });
}

#[test]
fn dispatch_window_events_and_zero_alloc_trait_updates() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (store, kb_height, sa_top) = rt.run(|| {
        let store = ReactiveTraitStore::new_root(TraitStore::default());
        provide_root_trait_store(store.clone());

        let kb_height = Rc::new(Cell::new(0.0f32));
        let sa_top = Rc::new(Cell::new(0.0f32));
        let kb_c = Rc::clone(&kb_height);
        let sa_c = Rc::clone(&sa_top);

        create_effect(move || {
            kb_c.set(use_trait::<KeyboardInsets>().height);
        });
        create_effect(move || {
            sa_c.set(use_trait::<SafeAreaInsets>().top);
        });
        flush();
        (store, kb_height, sa_top)
    });

    // Build canonical SERVICE_WINDOW batch with both KeyboardInsets (8B) and SafeAreaInsets (16B).
    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&320.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());

    let mut sa_payload = [0u8; 16];
    sa_payload[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    sa_payload[4..8].copy_from_slice(&0.0f32.to_le_bytes());
    sa_payload[8..12].copy_from_slice(&34.0f32.to_le_bytes());
    sa_payload[12..16].copy_from_slice(&0.0f32.to_le_bytes());

    let mut builder = NvHostEventBatchBuilder::with_capacity(128);
    builder
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_payload)
        .expect("push kb");
    builder
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &sa_payload)
        .expect("push sa");
    let batch = builder.into_bytes();

    // Warm up once.
    let summary = rt.run(|| {
        let s = dispatch_window_events(&batch, &store).expect("valid batch");
        flush();
        s
    });
    assert!(summary.any_trait_changed);
    assert!(!summary.has_other_records);
    assert_eq!(kb_height.get(), 320.0);
    assert_eq!(sa_top.get(), 44.0);

    // Steady-state alternating updates + effect flush MUST perform 0 heap allocations!
    let mut kb_alt = [0u8; 8];
    kb_alt[0..4].copy_from_slice(&280.0f32.to_le_bytes());
    kb_alt[4..6].copy_from_slice(&200u16.to_le_bytes());
    kb_alt[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());
    let mut b2 = NvHostEventBatchBuilder::with_capacity(64);
    b2.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_alt)
        .expect("push kb alt");
    let batch2 = b2.into_bytes();

    let (_, stats) = measure_allocs(|| {
        rt.run(|| {
            for _ in 0..50 {
                let s1 = dispatch_window_events(&batch2, &store).expect("batch2");
                assert!(s1.any_trait_changed);
                flush();
                let s2 = dispatch_window_events(&batch, &store).expect("batch1");
                assert!(s2.any_trait_changed);
                flush();
            }
        });
    });
    assert_eq!(kb_height.get(), 320.0);
    assert_eq!(
        stats.allocs, 0,
        "ReactiveTraitStore window inset dispatch + Effect flush must perform 0 allocs, got {stats:?}"
    );
}

#[test]
fn update_viewport_and_apply_overrides_batch_multi_trait_effects_in_auto_mode() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = ReactiveTraitStore::new_root(TraitStore::default());
        provide_root_trait_store(store.clone());

        // Start in Compact + Portrait.
        store.update_viewport(400.0, 800.0);

        let viewport_runs = Rc::new(Cell::new(0usize));
        let vr = Rc::clone(&viewport_runs);
        create_effect(move || {
            let _ = use_trait::<SizeClass>();
            let _ = use_trait::<ViewportOrientation>();
            vr.set(vr.get() + 1);
        });
        assert_eq!(viewport_runs.get(), 1);

        // Simultaneously flip BOTH SizeClass (Compact -> Regular) AND Orientation (Portrait -> Landscape)!
        let mask = store.update_viewport(900.0, 500.0);
        assert!(mask.size_class_changed);
        assert!(mask.orientation_changed);
        assert_eq!(
            viewport_runs.get(),
            2,
            "update_viewport must batch multi-trait notifications so dual observer runs strictly once"
        );

        // Dual observer for `set` (specific trait + use_environment) must run strictly once.
        let set_runs = Rc::new(Cell::new(0usize));
        let sr = Rc::clone(&set_runs);
        create_effect(move || {
            let _ = use_trait::<ColorScheme>();
            let _ = use_environment();
            sr.set(sr.get() + 1);
        });
        assert_eq!(set_runs.get(), 1);
        assert!(store.set::<ColorScheme>(ColorScheme::Dark));
        assert_eq!(set_runs.get(), 2);

        // Multi-trait `apply_overrides` must batch notifications so dual observer runs strictly once.
        let mut overrides = TraitOverrides::new();
        overrides.set::<ColorScheme>(ColorScheme::Light);
        overrides.set::<SizeClass>(SizeClass::Expanded);
        store.apply_overrides(&overrides);
        assert_eq!(set_runs.get(), 3);
        assert_eq!(viewport_runs.get(), 3);
    });
}

/// The OS reduced-motion preference reaches `use_trait::<ReducedMotion>()` through its
/// `SERVICE_WINDOW` record; an unchanged value is not a change.
#[test]
fn dispatch_window_events_updates_reduced_motion() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let (store, seen) = rt.run(|| {
        let store = ReactiveTraitStore::new_root(TraitStore::default());
        provide_root_trait_store(store.clone());
        let seen = Rc::new(Cell::new(false));
        let s = Rc::clone(&seen);
        create_effect(move || s.set(use_trait::<ReducedMotion>()));
        flush();
        (store, seen)
    });
    let batch = |v: u32| {
        let mut b = NvHostEventBatchBuilder::with_capacity(64);
        b.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &v.to_le_bytes()).expect("push");
        b.into_bytes()
    };
    let on = batch(1);
    rt.run(|| {
        let d = dispatch_window_events(&on, &store).expect("valid batch");
        assert!(d.any_trait_changed && !d.has_other_records);
        flush();
        assert!(!dispatch_window_events(&on, &store).expect("valid batch").any_trait_changed);
    });
    assert!(seen.get());
    rt.run(|| {
        assert!(dispatch_window_events(&batch(0), &store).expect("valid batch").any_trait_changed);
        flush();
    });
    assert!(!seen.get());
}

#[test]
fn display_cutout_window_event_updates_reactive_trait_and_dedups() {
    use nativeview_abi::{DisplayCutout, DisplayCutoutKind, NV_EVENT_WINDOW_DISPLAY_CUTOUT};

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let store = rt.run(|| ReactiveTraitStore::new_root(TraitStore::new()));
    let seen = Rc::new(Cell::new(DisplayCutout::NONE));
    let seen_c = Rc::clone(&seen);
    let store_c = store.clone();
    rt.run(|| {
        provide_root_trait_store(store_c);
        create_effect(move || {
            seen_c.set(use_trait::<DisplayCutout>());
        });
        flush();
    });
    assert_eq!(seen.get(), DisplayCutout::NONE);

    let di = DisplayCutout::dynamic_island(393.0);
    let (buf, len) = di.to_le_bytes();
    let mut b = NvHostEventBatchBuilder::with_capacity(160);
    b.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &buf[..len])
        .expect("push cutout");
    let bytes = b.into_bytes();

    rt.run(|| {
        let d = dispatch_window_events(&bytes, &store).expect("valid batch");
        assert!(d.any_trait_changed && !d.has_other_records);
        flush();
        let d2 = dispatch_window_events(&bytes, &store).expect("valid batch");
        assert!(!d2.any_trait_changed);
    });
    assert_eq!(seen.get().kind, DisplayCutoutKind::DynamicIsland);
    assert_eq!(seen.get(), di);
}

#[test]
fn display_corners_window_event_updates_reactive_trait_and_dedups() {
    use nativeview_abi::{DisplayCornerRadii, NV_EVENT_WINDOW_DISPLAY_CORNERS};

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    let store = rt.run(|| ReactiveTraitStore::new_root(TraitStore::new()));
    let seen = Rc::new(Cell::new(DisplayCornerRadii::ZERO));
    let runs = Rc::new(Cell::new(0usize));
    let seen_c = Rc::clone(&seen);
    let runs_c = Rc::clone(&runs);
    let store_c = store.clone();
    rt.run(|| {
        provide_root_trait_store(store_c);
        create_effect(move || {
            runs_c.set(runs_c.get() + 1);
            seen_c.set(use_trait::<DisplayCornerRadii>());
        });
        flush();
    });
    assert_eq!(seen.get(), DisplayCornerRadii::ZERO);
    assert_eq!(runs.get(), 1);

    let batch_from = |payload: &[u8]| {
        let mut b = NvHostEventBatchBuilder::with_capacity(64);
        b.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, payload)
            .expect("push display corners");
        b.into_bytes()
    };

    let continuous = DisplayCornerRadii::new(55.0, 55.0, 55.0, 55.0, true);
    let continuous_bytes = batch_from(&continuous.to_le_bytes());
    rt.run(|| {
        let d = dispatch_window_events(&continuous_bytes, &store).expect("valid batch");
        assert!(d.any_trait_changed && !d.has_other_records);
        flush();
        let d2 = dispatch_window_events(&continuous_bytes, &store).expect("valid batch");
        assert!(!d2.any_trait_changed && !d2.has_other_records);
        flush();
    });
    assert_eq!(seen.get(), continuous);
    assert_eq!(runs.get(), 2);

    // Changing only `continuous` (true -> false) must notify subscribers.
    let circular = DisplayCornerRadii::new(55.0, 55.0, 55.0, 55.0, false);
    let circular_bytes = batch_from(&circular.to_le_bytes());
    rt.run(|| {
        let d = dispatch_window_events(&circular_bytes, &store).expect("valid batch");
        assert!(d.any_trait_changed && !d.has_other_records);
        flush();
    });
    assert_eq!(seen.get(), circular);
    assert_eq!(runs.get(), 3);

    // Invalid length (16 bytes) and out-of-range `continuous` (2) are ignored cleanly.
    let short_bytes = batch_from(&[0u8; 16]);
    let mut bad_cont_payload = continuous.to_le_bytes();
    bad_cont_payload[16..20].copy_from_slice(&2u32.to_le_bytes());
    let bad_cont_bytes = batch_from(&bad_cont_payload);
    rt.run(|| {
        assert!(!dispatch_window_events(&short_bytes, &store).expect("valid batch").any_trait_changed);
        assert!(!dispatch_window_events(&bad_cont_bytes, &store).expect("valid batch").any_trait_changed);
        flush();
    });
    assert_eq!(seen.get(), circular);
    assert_eq!(runs.get(), 3);
}
