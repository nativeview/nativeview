//! Reactive `SafeArea` and `TraitValueScope` safe-area inset integration tests.

use nativeview_abi::{EdgeInsets, FrameId, SurfaceId};
use nativeview_interop::traits::{
    use_trait, ReactiveTraitStore, SafeAreaEdges, SafeAreaInsets, TraitStore,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Layout, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;
use nativeview_view::{
    use_safe_area_insets, use_window_safe_area_insets, SafeArea, TraitProvider, TraitValueScope,
};

#[test]
fn trait_value_scope_reads_parent_not_self_across_updates() {
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            TraitValueScope::<SafeAreaInsets, _>::new(
                || use_trait::<SafeAreaInsets>().consuming(SafeAreaEdges::TOP),
                Text(|| {
                    let s = use_trait::<SafeAreaInsets>();
                    format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                }),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let text_node = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:0:34:0"
    );

    // Rotate portrait -> landscape: override closure must re-read parent store, never its own layer.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0)));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:59:21:59"
    );

    // Rotate back to portrait: top stays consumed, bottom restores to 34.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0)));
    });
    surface.reconcile(FrameId(3));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:0:34:0"
    );
}

#[test]
fn view_safe_area_pads_consumes_and_exposes_window_insets_without_ui() {
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            SafeArea::new()
                .test_id("outer-sa")
                .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
                .base_padding(EdgeInsets::all(8.0))
                .children((
                    Text(|| {
                        let s = use_safe_area_insets();
                        format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                    })
                    .test_id("scoped"),
                    Text(|| {
                        let s = use_window_safe_area_insets();
                        format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                    })
                    .test_id("raw"),
                    SafeArea::new()
                        .test_id("inner-sa")
                        .child(Text("inner")),
                )),
        )
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().find_by_test_id("outer-sa").expect("outer");
    let outer_l = surface.store().try_row::<Layout>(outer).expect("layout");
    assert_eq!(outer_l.padding_top().value(), 67.0);
    assert_eq!(outer_l.padding_bottom().value(), 8.0);

    let scoped = surface.store().find_by_test_id("scoped").expect("scoped");
    let raw_node = surface.store().find_by_test_id("raw").expect("raw");
    assert_eq!(surface.store().row::<TextContent>(scoped).text(), "0:0:34:0");
    assert_eq!(surface.store().row::<TextContent>(raw_node).text(), "59:0:34:0");

    let inner = surface.store().find_by_test_id("inner-sa").expect("inner");
    let inner_l = surface.store().try_row::<Layout>(inner).expect("inner layout");
    assert_eq!(inner_l.padding_top().value(), 0.0);
    assert_eq!(inner_l.padding_bottom().value(), 34.0);
}

#[test]
fn view_safe_area_caller_nv_style_padding_merges_additively_with_insets() {
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 20.0, 34.0, 16.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            (
                SafeArea::new()
                    .test_id("sa-all")
                    .nv_style(TypedStyle::new().padding(12.0))
                    .child(Text("all")),
                SafeArea::new()
                    .test_id("sa-partial")
                    .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
                    .base_padding(EdgeInsets::all(8.0))
                    .nv_style(TypedStyle::new().padding_top(12.0))
                    .child(Text("partial")),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let sa_all = surface.store().find_by_test_id("sa-all").expect("sa-all");
    let all_l = surface.store().try_row::<Layout>(sa_all).expect("layout");
    assert_eq!(all_l.padding_top().value(), 71.0);
    assert_eq!(all_l.padding_right().value(), 32.0);
    assert_eq!(all_l.padding_bottom().value(), 46.0);
    assert_eq!(all_l.padding_left().value(), 28.0);

    let sa_partial = surface
        .store()
        .find_by_test_id("sa-partial")
        .expect("sa-partial");
    let part_l = surface
        .store()
        .try_row::<Layout>(sa_partial)
        .expect("layout");
    assert_eq!(part_l.padding_top().value(), 71.0);
    assert_eq!(part_l.padding_right().value(), 28.0);
    assert_eq!(part_l.padding_bottom().value(), 8.0);
    assert_eq!(part_l.padding_left().value(), 24.0);

    // Rotate to zero insets: caller padding stays intact while safe-area drops cleanly to 0.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::ZERO));
    });
    surface.reconcile(FrameId(2));
    let all_l2 = surface.store().try_row::<Layout>(sa_all).expect("layout");
    assert_eq!(all_l2.padding_top().value(), 12.0);
    assert_eq!(all_l2.padding_right().value(), 12.0);
    assert_eq!(all_l2.padding_bottom().value(), 12.0);
    assert_eq!(all_l2.padding_left().value(), 12.0);
}

#[test]
fn view_safe_area_inherited_rtl_preserves_logical_inline_and_asymmetric_notch() {
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 0.0, 0.0, 59.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            Node::new().style(TypedStyle::new().rtl()).children((
                SafeArea::new()
                    .test_id("sa-inherited-rtl")
                    .nv_style(TypedStyle::new().padding_inline_start(16.0))
                    .child(Text("rtl-child")),
                SafeArea::new()
                    .test_id("sa-explicit-rtl")
                    .nv_style(TypedStyle::new().rtl().padding_inline_start(16.0))
                    .child(Text("explicit-rtl")),
            )),
        )
    });

    surface.reconcile(FrameId(1));

    // Inherited RTL: keeps logical inline (start=16, end=0) + physical overlay (59, 0).
    let inh = surface.store().find_by_test_id("sa-inherited-rtl").expect("inh");
    let inh_l = surface.store().row::<Layout>(inh);
    assert!(inh_l.padding_inline_logical());
    assert_eq!(inh_l.padding_left().value(), 16.0);
    assert_eq!(inh_l.padding_right().value(), 0.0);
    assert_eq!((inh_l.padding_phys_left(), inh_l.padding_phys_right()), (59.0, 0.0));

    // Explicit RTL: resolves directly to physical left=59, right=16 with zero physical overlay.
    let exp = surface.store().find_by_test_id("sa-explicit-rtl").expect("exp");
    let exp_l = surface.store().row::<Layout>(exp);
    assert!(!exp_l.padding_inline_logical());
    assert_eq!(exp_l.padding_left().value(), 59.0);
    assert_eq!(exp_l.padding_right().value(), 16.0);
    assert_eq!((exp_l.padding_phys_left(), exp_l.padding_phys_right()), (0.0, 0.0));

    // Collapse insets to symmetric zero: physical overlay clears cleanly.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::ZERO));
    });
    surface.reconcile(FrameId(2));
    let inh_l2 = surface.store().row::<Layout>(inh);
    assert!(inh_l2.padding_inline_logical());
    assert_eq!(inh_l2.padding_left().value(), 16.0);
    assert_eq!(inh_l2.padding_right().value(), 0.0);
    assert_eq!((inh_l2.padding_phys_left(), inh_l2.padding_phys_right()), (0.0, 0.0));
}

#[test]
fn display_cutout_hooks_read_scoped_simulation_and_raw_os_cutout() {
    use nativeview_view::{
        use_display_cutout, use_window_display_cutout, DisplayCutout,
    };

    let mut raw = TraitStore::new();
    raw.set::<DisplayCutout>(DisplayCutout::iphone_notch(390.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            TraitValueScope::<DisplayCutout, _>::new(
                || DisplayCutout::dynamic_island(393.0).as_simulated(),
                (
                    Text(|| {
                        let c = use_display_cutout();
                        format!("{}:{}", c.kind.as_str(), c.is_simulated())
                    })
                    .test_id("scoped-cutout"),
                    Text(|| {
                        let c = use_window_display_cutout();
                        format!("{}:{}", c.kind.as_str(), c.is_simulated())
                    })
                    .test_id("raw-cutout"),
                ),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let scoped = surface.store().find_by_test_id("scoped-cutout").expect("scoped");
    let raw_node = surface.store().find_by_test_id("raw-cutout").expect("raw");
    assert_eq!(surface.store().row::<TextContent>(scoped).text(), "dynamic-island:true");
    assert_eq!(surface.store().row::<TextContent>(raw_node).text(), "notch:false");
}

#[test]
fn display_corner_radii_hooks_read_scoped_override_and_window_event_dispatch() {
    use nativeview_abi::{
        NvHostEventBatchBuilder, NV_EVENT_WINDOW_DISPLAY_CORNERS, SERVICE_WINDOW,
    };
    use nativeview_interop::traits::dispatch_window_events;
    use nativeview_view::{
        use_display_corner_radii, use_window_display_corner_radii, DisplayCornerRadii,
    };

    let mut raw = TraitStore::new();
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::uniform(55.0, true));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            (
                Text(|| {
                    let c = use_display_corner_radii();
                    format!(
                        "{}:{}:{}:{}:{}",
                        c.top_left, c.top_right, c.bottom_right, c.bottom_left, c.is_continuous()
                    )
                })
                .test_id("unscoped-corners"),
                TraitValueScope::<DisplayCornerRadii, _>::new(
                    || DisplayCornerRadii::new(16.0, 16.0, 24.0, 24.0, false),
                    (
                        Text(|| {
                            let c = use_display_corner_radii();
                            format!(
                                "{}:{}:{}:{}:{}",
                                c.top_left,
                                c.top_right,
                                c.bottom_right,
                                c.bottom_left,
                                c.is_continuous()
                            )
                        })
                        .test_id("scoped-corners"),
                        Text(|| {
                            let c = use_window_display_corner_radii();
                            format!(
                                "{}:{}:{}:{}:{}",
                                c.top_left,
                                c.top_right,
                                c.bottom_right,
                                c.bottom_left,
                                c.is_continuous()
                            )
                        })
                        .test_id("window-corners"),
                    ),
                ),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let unscoped = surface.store().find_by_test_id("unscoped-corners").expect("unscoped");
    let scoped = surface.store().find_by_test_id("scoped-corners").expect("scoped");
    let window = surface.store().find_by_test_id("window-corners").expect("window");
    assert_eq!(surface.store().row::<TextContent>(unscoped).text(), "55:55:55:55:true");
    assert_eq!(surface.store().row::<TextContent>(scoped).text(), "16:16:24:24:false");
    assert_eq!(surface.store().row::<TextContent>(window).text(), "55:55:55:55:true");

    // Dispatch canonical NV_EVENT_WINDOW_DISPLAY_CORNERS push: unscoped & window hooks update,
    // while TraitValueScope override remains isolated.
    let updated = DisplayCornerRadii::new(38.0, 38.0, 44.0, 44.0, true);
    let mut b = NvHostEventBatchBuilder::with_capacity(64);
    b.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, &updated.to_le_bytes())
        .expect("push display corners");
    let batch = b.into_bytes();

    surface.run_in_runtime(|| {
        let d = dispatch_window_events(&batch, &store).expect("valid batch");
        assert!(d.any_trait_changed && !d.has_other_records);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<TextContent>(unscoped).text(), "38:38:44:44:true");
    assert_eq!(surface.store().row::<TextContent>(scoped).text(), "16:16:24:24:false");
    assert_eq!(surface.store().row::<TextContent>(window).text(), "38:38:44:44:true");

    // Malformed payload (`continuous = 2`) is rejected without disturbing live state.
    let mut bad_payload = updated.to_le_bytes();
    bad_payload[16..20].copy_from_slice(&2u32.to_le_bytes());
    let mut b_bad = NvHostEventBatchBuilder::with_capacity(64);
    b_bad
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, &bad_payload)
        .expect("push bad display corners");
    let bad_batch = b_bad.into_bytes();

    surface.run_in_runtime(|| {
        let d = dispatch_window_events(&bad_batch, &store).expect("valid batch");
        assert!(!d.any_trait_changed);
    });
    surface.reconcile(FrameId(3));
    assert_eq!(surface.store().row::<TextContent>(window).text(), "38:38:44:44:true");
}

#[test]
fn browser_viewport_alignment_hook_reads_root_updates_and_scoped_overrides() {
    use nativeview_abi::{infer_browser_viewport_alignment, SafariViewportInput};
    use nativeview_view::{
        use_browser_viewport_alignment, BrowserViewportAlignment, FoldableDisplayMode,
        SafariToolbarMode,
    };

    const IOS26_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";

    let store = ReactiveTraitStore::new_root(TraitStore::new());
    let store_for_mount = store.clone();

    let override_alignment = BrowserViewportAlignment {
        display_corners: DisplayCornerRadii::iphone_duo_cover(false, false),
        screen_width: 466.0,
        screen_height: 678.0,
        top_inset: Some(0.0),
        visible_bottom: Some(580.0),
        toolbar_side_inset: Some(24.0),
        right_rail: 84.0,
        toolbar_mode: SafariToolbarMode::Bottom,
        foldable_mode: FoldableDisplayMode::CoverPortrait,
        is_safari: true,
        is_iphone: true,
        ios_major_version: 27,
        can_render_under_toolbar: true,
        ..BrowserViewportAlignment::NONE
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            (
                Text(|| {
                    let a = use_browser_viewport_alignment();
                    format!(
                        "{}:{:?}:{:?}:{}",
                        a.can_render_under_toolbar,
                        a.toolbar_mode,
                        a.foldable_mode,
                        a.right_rail
                    )
                })
                .test_id("root-align"),
                TraitValueScope::<BrowserViewportAlignment, _>::new(
                    move || override_alignment,
                    Text(|| {
                        let a = use_browser_viewport_alignment();
                        format!(
                            "{}:{:?}:{:?}:{}",
                            a.can_render_under_toolbar,
                            a.toolbar_mode,
                            a.foldable_mode,
                            a.right_rail
                        )
                    })
                    .test_id("scoped-align"),
                ),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let root_node = surface.store().find_by_test_id("root-align").expect("root-align");
    let scoped_node = surface.store().find_by_test_id("scoped-align").expect("scoped-align");
    assert_eq!(
        surface.store().row::<TextContent>(root_node).text(),
        "false:NotApplicable:None:0"
    );
    assert_eq!(
        surface.store().row::<TextContent>(scoped_node).text(),
        "true:Bottom:CoverPortrait:84"
    );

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
    surface.run_in_runtime(|| {
        assert!(store.set_browser_viewport_alignment(compact));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(root_node).text(),
        "true:Compact:None:0"
    );
    assert_eq!(
        surface.store().row::<TextContent>(scoped_node).text(),
        "true:Bottom:CoverPortrait:84"
    );
}
