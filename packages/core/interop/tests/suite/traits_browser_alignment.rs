//! `BrowserViewportAlignment` built-in trait slot 22, sanitization, revision dedup,
//! `TraitOverrides`, and reactive subscription isolation tests for `nativeview-interop`.

use nativeview_interop::traits::{
    infer_browser_viewport_alignment, BrowserViewportAlignment, BuiltinTraitSlot,
    DisplayCornerRadii, FoldableDisplayMode, SafariToolbarMode, SafariViewportInput,
    TraitEnvironment, TraitOverrides, TraitStore, BUILTIN_TRAIT_COUNT,
};

const IOS26_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";

#[test]
fn browser_viewport_alignment_slot_22_sanitization_dedup_and_overrides() {
    assert_eq!(BUILTIN_TRAIT_COUNT, 23);
    assert_eq!(BuiltinTraitSlot::BrowserViewportAlignment.index(), 22);
    assert_eq!(BuiltinTraitSlot::BrowserViewportAlignment.bit(), 1u32 << 22);

    let mut store = TraitStore::new();
    assert_eq!(store.get::<BrowserViewportAlignment>(), BrowserViewportAlignment::NONE);
    assert_eq!(store.revision::<BrowserViewportAlignment>(), 0);

    let compact = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26_UA,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        small_viewport_height: 695.0,
        large_viewport_height: 735.0,
        viewport_width: 393.0,
        viewport_height: 695.0,
        visual_viewport_height: 695.0,
        ..Default::default()
    });
    assert!(compact.can_render_under_toolbar);
    assert!(store.set_browser_viewport_alignment(compact));
    assert_eq!(store.get::<BrowserViewportAlignment>(), compact);
    assert_eq!(store.revision::<BrowserViewportAlignment>(), 1);
    assert!(!store.set_browser_viewport_alignment(compact));
    assert_eq!(store.revision::<BrowserViewportAlignment>(), 1);

    // Dirty NaN/Inf/negative values sanitize cleanly and repeated dirty writes do not bump revision.
    let dirty = BrowserViewportAlignment {
        display_corners: DisplayCornerRadii {
            top_left: f32::NAN,
            top_right: -8.0,
            bottom_right: 44.0,
            bottom_left: f32::INFINITY,
            continuous: 3,
        },
        screen_width: -10.0,
        screen_height: f32::NAN,
        top_inset: Some(f32::NAN),
        visible_bottom: Some(-5.0),
        large_viewport_height: Some(f32::INFINITY),
        compact_expanded_bottom: Some(600.0),
        toolbar_side_inset: Some(-12.0),
        right_rail: f32::NEG_INFINITY,
        toolbar_mode: SafariToolbarMode::Bottom,
        foldable_mode: FoldableDisplayMode::CoverPortrait,
        is_safari: true,
        is_pwa: false,
        is_iphone: true,
        ios_major_version: 26,
        landscape: false,
        can_render_under_toolbar: true,
    };
    assert!(store.set_browser_viewport_alignment(dirty));
    let sanitized = store.get::<BrowserViewportAlignment>();
    assert_eq!(sanitized.display_corners, DisplayCornerRadii::new(0.0, 0.0, 44.0, 0.0, true));
    assert_eq!(sanitized.screen_width, 0.0);
    assert_eq!(sanitized.screen_height, 0.0);
    assert_eq!(sanitized.top_inset, None);
    assert_eq!(sanitized.visible_bottom, Some(0.0));
    assert_eq!(sanitized.large_viewport_height, None);
    assert_eq!(sanitized.compact_expanded_bottom, Some(600.0));
    assert_eq!(sanitized.toolbar_side_inset, Some(0.0));
    assert_eq!(sanitized.right_rail, 0.0);
    assert!(!sanitized.can_render_under_toolbar);
    assert_eq!(store.revision::<BrowserViewportAlignment>(), 2);
    assert!(!store.set_browser_viewport_alignment(dirty));
    assert_eq!(store.revision::<BrowserViewportAlignment>(), 2);

    // TraitOverrides + TraitEnvironment equality & apply_overrides bitmask.
    let ov_compact = TraitOverrides::single::<BrowserViewportAlignment>(compact);
    let ov_none = TraitOverrides::single::<BrowserViewportAlignment>(BrowserViewportAlignment::NONE);
    assert_ne!(ov_compact, ov_none);
    let env_compact = TraitEnvironment::new().with_overrides(&ov_compact);
    let env_none = TraitEnvironment::new().with_overrides(&ov_none);
    assert_ne!(env_compact, env_none);
    assert_eq!(env_compact.get::<BrowserViewportAlignment>(), compact);

    let (changed, _) = store.apply_overrides(&ov_compact);
    assert_ne!(changed & BuiltinTraitSlot::BrowserViewportAlignment.bit(), 0);
    assert_eq!(store.get::<BrowserViewportAlignment>(), compact);
}

#[cfg(feature = "reactive")]
#[test]
fn browser_viewport_alignment_reactive_subscription_is_isolated() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_interop::traits::{
        provide_root_trait_store, use_trait, ColorScheme, ReactiveTraitStore,
    };
    use nativeview_reactive::{create_effect, FlushMode, ReactiveRuntime};

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = ReactiveTraitStore::new_root(TraitStore::new());
        provide_root_trait_store(store.clone());

        let align_runs = Rc::new(Cell::new(0u32));
        let scheme_runs = Rc::new(Cell::new(0u32));
        let seen = Rc::new(Cell::new(BrowserViewportAlignment::NONE));

        {
            let align_runs = Rc::clone(&align_runs);
            let seen = Rc::clone(&seen);
            let _e1 = create_effect(move || {
                align_runs.set(align_runs.get() + 1);
                seen.set(use_trait::<BrowserViewportAlignment>());
            });
        }
        {
            let scheme_runs = Rc::clone(&scheme_runs);
            let _e2 = create_effect(move || {
                scheme_runs.set(scheme_runs.get() + 1);
                let _ = use_trait::<ColorScheme>();
            });
        }

        assert_eq!(align_runs.get(), 1);
        assert_eq!(scheme_runs.get(), 1);

        let bottom = infer_browser_viewport_alignment(SafariViewportInput {
            user_agent: IOS26_UA,
            screen_width: 393.0,
            screen_height: 852.0,
            dpr: 3.0,
            small_viewport_height: 635.0,
            large_viewport_height: 735.0,
            viewport_width: 393.0,
            viewport_height: 635.0,
            visual_viewport_height: 635.0,
            ..Default::default()
        });
        assert!(store.set_browser_viewport_alignment(bottom));
        assert_eq!(align_runs.get(), 2);
        assert_eq!(scheme_runs.get(), 1);
        assert_eq!(seen.get(), bottom);

        // Repeating identical alignment does not re-trigger observers.
        assert!(!store.set_browser_viewport_alignment(bottom));
        assert_eq!(align_runs.get(), 2);
    });
}
