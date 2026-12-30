//! Headless integration tests for Slice 3B: floating concentric `Sheet`, first-party `Drawer`,
//! `BottomSheet` floating pass-through, and hardware-corner-aware `RoundedScreen`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    infer_browser_viewport_alignment, EventBatchBuf, EventFlags, FrameId, InteractionEvent,
    KeyboardInsetFlags, KeyboardInsets, PointerEventInput, SafeAreaInsets, SafariToolbarMode,
    SafariViewportInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{
    ContainerSize, Locale, ReactiveTraitStore, RealizedTables, TraitStore,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{Length, NodeId};
use nativeview_style::tw;
use nativeview_tables::shape::{BoxShapeRes, BoxShapeView, CornerKind, CornerSpec};
use nativeview_tables::tables::{
    Accessibility, CornerShapeKind, DebugId, Layout, Overflow, Overlay, OverlayFlags,
    OverlayLayer, Position, Transform, Visual,
};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitProvider, view};

fn read_corners(surface: &ReactiveSurface, node: NodeId) -> [CornerSpec; 4] {
    let vis = surface
        .store()
        .try_row::<Visual>(node)
        .expect("visual row on node");
    let shape_id = vis.border_shape();
    assert!(!shape_id.is_none(), "expected explicit border_shape on node");
    let shape = surface.store().resource::<BoxShapeRes>(shape_id);
    let corners = match shape {
        Some(BoxShapeView::Rect { corners }) => Some(corners),
        _ => None,
    };
    assert!(corners.is_some(), "expected BoxShapeView::Rect, got {shape:?}");
    corners.expect("checked above")
}

fn find_by_slot(surface: &ReactiveSurface, slot: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
    })
}

#[test]
fn drawer_floating_concentric_corners_across_iphone_android_duo_and_desktop() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro());
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 62.0, right: 0.0, bottom: 34.0, left: 0.0 });
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    Drawer(open: true, test_id: "concentric-drawer", title: "Filters") {
                        Text("Drawer body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. iPhone 16/17 Pro (62pt continuous) with default 8pt inset -> 54pt Squircle outer corners,
    //    38pt Squircle inner corners, zero horizontal overflow (width Auto, left/right 8px),
    //    and safe-area bottom adjusted from 34pt -> 26pt (no double-padding).
    let node = surface.store().get_by_test_id("concentric-drawer").unwrap();
    let corners = read_corners(&surface, node);
    assert_eq!(corners[0], CornerSpec::new(38.0, CornerKind::Squircle));
    assert_eq!(corners[1], CornerSpec::new(38.0, CornerKind::Squircle));
    assert_eq!(corners[2], CornerSpec::new(54.0, CornerKind::Squircle));
    assert_eq!(corners[3], CornerSpec::new(54.0, CornerKind::Squircle));
    let lay = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay.position(), Position::Fixed);
    assert_eq!(lay.inset_left(), Length::points(8.0));
    assert_eq!(lay.inset_right(), Length::points(8.0));
    assert_eq!(lay.inset_bottom(), Length::points(8.0));
    assert!(lay.inset_top().is_auto());
    assert!(lay.width().is_auto(), "floating bottom drawer must use width: auto to prevent overflow");
    assert_eq!(lay.padding_bottom(), Length::points(26.0));

    // 2. Android Pixel (42dp circular) -> 34dp Round outer corners!
    surface.run_in_runtime(|| traits.set::<DisplayCornerRadii>(DisplayCornerRadii::android_pixel()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let corners_px = read_corners(&surface, node);
    assert_eq!(corners_px[2], CornerSpec::new(34.0, CornerKind::Round));
    assert_eq!(corners_px[3], CornerSpec::new(34.0, CornerKind::Round));

    // 3. Asymmetric iPhone Duo cover portrait ([8, 56, 56, 8] continuous) -> BR 48pt, BL 8pt floor!
    surface.run_in_runtime(|| traits.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_duo_cover(false, false)));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let corners_duo = read_corners(&surface, node);
    assert_eq!(corners_duo[2], CornerSpec::new(48.0, CornerKind::Squircle));
    assert_eq!(corners_duo[3], CornerSpec::new(8.0, CornerKind::Squircle));

    // 4. Square desktop display -> 24pt Squircle fallback outer corners!
    surface.run_in_runtime(|| traits.set::<DisplayCornerRadii>(DisplayCornerRadii::ZERO));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    let corners_desk = read_corners(&surface, node);
    assert_eq!(corners_desk[2], CornerSpec::new(24.0, CornerKind::Squircle));
    assert_eq!(corners_desk[3], CornerSpec::new(24.0, CornerKind::Squircle));

    // 5. Soft keyboard lift on iPhone -> bottom lifts to kb.height + inset_px (308px),
    //    lifted_from_edge switches bottom corners to 24pt Squircle fallback, and zero double-padding.
    surface.run_in_runtime(|| {
        traits.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro());
        traits.set::<KeyboardInsets>(KeyboardInsets::new(300.0, 250, KeyboardInsetFlags::VISIBLE));
    });
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let lay_kb = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay_kb.inset_bottom(), Length::points(308.0));
    assert_eq!(lay_kb.padding_bottom(), Length::points(0.0));
    let corners_kb = read_corners(&surface, node);
    assert_eq!(corners_kb[2], CornerSpec::new(24.0, CornerKind::Squircle));
    assert_eq!(corners_kb[3], CornerSpec::new(24.0, CornerKind::Squircle));
}

#[test]
fn drawer_supports_all_four_edges_rtl_non_modal_and_bottom_sheet_floating_passthrough() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(1024.0, 768.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::uniform(40.0, true));
    raw.set::<Locale>(Locale::new("ar"));
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let edge_slot = Rc::new(Cell::new(Option::<LocalSignal<SheetEdge>>::None));
    let edge_cap = Rc::clone(&edge_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let edge_sig = LocalSignal::new(SheetEdge::Leading);
        edge_cap.set(Some(edge_sig));
        let modal_sig = Signal::new(false);
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Drawer(
                        open: true,
                        edge: move || edge_sig.get(),
                        modal: modal_sig,
                        width_px: 320.0,
                        inset_px: 10.0,
                        test_id: "edge-drawer",
                    ) {
                        Text("Edge content")
                    }
                    BottomSheet(
                        open: true,
                        floating: true,
                        inset_px: 12.0,
                        test_id: "floating-bs",
                    ) {
                        Text("Floating bottom sheet")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let edge_sig = edge_slot.get().expect("edge_sig mounted");

    // Leading in RTL resolves to physical Right: top/bottom/right = 10px, left = Auto, height = Auto!
    let node = surface.store().get_by_test_id("edge-drawer").unwrap();
    let lay_r = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay_r.inset_top(), Length::points(10.0));
    assert_eq!(lay_r.inset_bottom(), Length::points(10.0));
    assert_eq!(lay_r.inset_right(), Length::points(10.0));
    assert!(lay_r.inset_left().is_auto());
    assert!(lay_r.height().is_auto(), "floating horizontal drawer must use height: auto");
    assert_eq!(lay_r.width(), Length::points(320.0));
    let corners_r = read_corners(&surface, node);
    // Right side: outer corners are TR (1) and BR (2) -> 40 - 10 = 30pt Squircle.
    assert_eq!(corners_r[1], CornerSpec::new(30.0, CornerKind::Squircle));
    assert_eq!(corners_r[2], CornerSpec::new(30.0, CornerKind::Squircle));
    // Non-modal preserves Hint layer (non-inert beside live content) and modal=false a11y.
    let ov = surface.store().try_row::<Overlay>(node).unwrap();
    assert_eq!(ov.layer(), OverlayLayer::Hint);
    assert!(!ov.options().contains(OverlayFlags::BACKDROP_SCRIM));
    assert!(!surface.store().try_row::<Accessibility>(node).unwrap().modal());

    // BottomSheet floating pass-through: inset = 12px -> 40 - 12 = 28pt Squircle bottom corners!
    let bs = surface.store().get_by_test_id("floating-bs").unwrap();
    let bs_lay = surface.store().try_row::<Layout>(bs).unwrap();
    assert_eq!(bs_lay.inset_left(), Length::points(12.0));
    assert_eq!(bs_lay.inset_right(), Length::points(12.0));
    assert_eq!(bs_lay.inset_bottom(), Length::points(12.0));
    assert!(bs_lay.width().is_auto());
    let bs_corners = read_corners(&surface, bs);
    assert_eq!(bs_corners[2], CornerSpec::new(28.0, CornerKind::Squircle));
    assert_eq!(bs_corners[3], CornerSpec::new(28.0, CornerKind::Squircle));

    // Switch Drawer to Top edge -> top/left/right = 10px, bottom = Auto, width = Auto, TL/TR = 30pt!
    surface.run_in_runtime(|| edge_sig.set(SheetEdge::Top));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let lay_t = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay_t.inset_top(), Length::points(10.0));
    assert_eq!(lay_t.inset_left(), Length::points(10.0));
    assert_eq!(lay_t.inset_right(), Length::points(10.0));
    assert!(lay_t.inset_bottom().is_auto());
    assert!(lay_t.width().is_auto());
    let corners_t = read_corners(&surface, node);
    assert_eq!(corners_t[0], CornerSpec::new(30.0, CornerKind::Squircle));
    assert_eq!(corners_t[1], CornerSpec::new(30.0, CornerKind::Squircle));

    // Switch to Trailing in RTL -> resolves to physical Left!
    surface.run_in_runtime(|| edge_sig.set(SheetEdge::Trailing));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let lay_l = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay_l.inset_left(), Length::points(10.0));
    assert!(lay_l.inset_right().is_auto());
    assert!(lay_l.height().is_auto());
    let corners_l = read_corners(&surface, node);
    assert_eq!(corners_l[0], CornerSpec::new(30.0, CornerKind::Squircle));
    assert_eq!(corners_l[3], CornerSpec::new(30.0, CornerKind::Squircle));
}

#[test]
fn drawer_footer_and_safari_under_toolbar_with_duo_right_rail_and_no_double_backdrop() {
    const IOS26: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";
    const IOS27: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1";

    let iphone_bottom = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 635.0,
        large_viewport_height: 735.0,
        viewport_width: 393.0,
        viewport_height: 635.0,
        visual_viewport_height: 635.0,
        ..Default::default()
    });
    assert!(iphone_bottom.can_render_under_toolbar);
    assert_eq!(iphone_bottom.toolbar_mode, SafariToolbarMode::Bottom);
    assert_eq!(iphone_bottom.extra_toolbar_height(34.0), 94.0);

    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(393.0, 635.0));
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 0.0, right: 0.0, bottom: 34.0, left: 0.0 });
    raw.set::<BrowserViewportAlignment>(iphone_bottom);
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Drawer(
                        open: true,
                        detents: vec![SheetDetent::Px(300.0)],
                        slots: SheetSlots {
                            footer: tw!("justify-end"),
                            ..Default::default()
                        },
                        footer: ChildrenFn::new(|| AnyView::new(Text("Done"))),
                        test_id: "safari-drawer",
                    ) {
                        Text("Safari body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Safari Bottom bar: extent extends by extra_toolbar_height(34) = 94 -> 394px, and
    //    inset_bottom_px extends by -(screen_bottom - visible_bottom) = 8 - (793 - 635) = -150px!
    let sheet_node = surface.store().get_by_test_id("safari-drawer").unwrap();
    let sheet_lay = surface.store().try_row::<Layout>(sheet_node).unwrap();
    assert_eq!(sheet_lay.height(), Length::points(394.0));
    assert_eq!(sheet_lay.inset_bottom(), Length::points(-150.0));
    assert_eq!(sheet_lay.padding_bottom(), Length::points(26.0));

    // Footer renders with a preceding Separator and aligns cleanly above Safari toolbar with zero
    // double-padding: root padding_bottom (26) + footer padding_bottom (158) = 184 == footer_bottom_inset(8, 34).
    let footer_node = find_by_slot(&surface, "sheet-footer").expect("sheet-footer mounted");
    let footer_lay = surface.store().try_row::<Layout>(footer_node).unwrap();
    assert_eq!(footer_lay.padding_left(), Length::points(22.0));
    assert_eq!(footer_lay.padding_right(), Length::points(22.0));
    assert_eq!(footer_lay.padding_bottom(), Length::points(158.0));
    assert!(
        find_by_slot(&surface, "separator").is_some(),
        "pinned sheet-footer must be preceded by a Separator"
    );

    // Zero double-backdrop `sheet-status-bar-tint` node (<dialog>::backdrop already covers status bar).
    assert!(
        find_by_slot(&surface, "sheet-status-bar-tint").is_none(),
        "sheet-status-bar-tint double-backdrop strip must not be mounted"
    );

    // 2. Safari Compact bar (svh = lvh - 40 = 695): below_icb = 793 - 695 = 98 -> inset_bottom = 8 - 98 = -90px!
    let iphone_compact = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 695.0,
        large_viewport_height: 735.0,
        viewport_width: 393.0,
        viewport_height: 695.0,
        visual_viewport_height: 695.0,
        ..Default::default()
    });
    assert_eq!(iphone_compact.toolbar_mode, SafariToolbarMode::Compact);
    surface.run_in_runtime(|| {
        traits.set::<ContainerSize>(ContainerSize::new(393.0, 695.0));
        traits.set::<BrowserViewportAlignment>(iphone_compact);
    });
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let sheet_lay_compact = surface.store().try_row::<Layout>(sheet_node).unwrap();
    assert_eq!(sheet_lay_compact.inset_bottom(), Length::points(-90.0));
    assert_eq!(sheet_lay_compact.height(), Length::points(300.0));

    // 3. Duo CoverPortrait (right_rail = 84px, toolbar_side_inset = 24px -> (16, 100)):
    //    inset_right_px = 8 - 84 = -76px so dialog spans behind rail, while padding_right adds 84px
    //    and footer right padding adds 16px (total 100px, zero double-pad).
    let duo_cp = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS27,
        screen_width: 466.0,
        screen_height: 678.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 580.0,
        large_viewport_height: 618.0,
        viewport_width: 382.0,
        viewport_height: 580.0,
        visual_viewport_height: 580.0,
        ..Default::default()
    });
    assert_eq!(duo_cp.right_rail, 84.0);
    surface.run_in_runtime(|| {
        traits.set::<ContainerSize>(ContainerSize::new(382.0, 580.0));
        traits.set::<BrowserViewportAlignment>(duo_cp);
    });
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    let sheet_lay_duo = surface.store().try_row::<Layout>(sheet_node).unwrap();
    assert_eq!(sheet_lay_duo.inset_right(), Length::points(-76.0));
    assert_eq!(sheet_lay_duo.padding_right(), Length::points(84.0));
    let footer_lay_duo = surface.store().try_row::<Layout>(footer_node).unwrap();
    assert_eq!(footer_lay_duo.padding_left(), Length::points(16.0));
    assert_eq!(footer_lay_duo.padding_right(), Length::points(16.0));

    // 4. Non-Safari native mobile safe area (bottom = 34 -> root_pad.bottom = 26):
    //    footer subtracts root_pad.bottom -> (md - 26).max(xs) = Theme::LIGHT.spacing.xs (zero double-pad!),
    //    square display uses spacing.md horizontal padding, and iPhone 16 Pro 62pt squircle corners
    //    apply concentric horizontal clearance ((62 - 8) * 0.42 = 22.68px). Also verify sheet-content
    //    clips vertical overflow (`Overflow::Auto`) so scrollable bodies never bleed over sheet-footer.
    let content_node = find_by_slot(&surface, "sheet-content").expect("sheet-content mounted");
    assert_eq!(
        surface.store().try_row::<Visual>(content_node).unwrap().overflow_y(),
        Overflow::Auto
    );
    surface.run_in_runtime(|| traits.set::<BrowserViewportAlignment>(BrowserViewportAlignment::NONE));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    let footer_lay_native = surface.store().try_row::<Layout>(footer_node).unwrap();
    assert_eq!(
        footer_lay_native.padding_bottom(),
        Length::points(Theme::LIGHT.spacing.xs)
    );
    assert_eq!(
        footer_lay_native.padding_left(),
        Length::points(Theme::LIGHT.spacing.md)
    );
    assert_eq!(
        footer_lay_native.padding_right(),
        Length::points(Theme::LIGHT.spacing.md)
    );
    surface.run_in_runtime(|| traits.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro()));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let footer_lay_iphone = surface.store().try_row::<Layout>(footer_node).unwrap();
    assert_eq!(footer_lay_iphone.padding_left(), Length::points(54.0 * 0.42));
    assert_eq!(footer_lay_iphone.padding_right(), Length::points(54.0 * 0.42));
}

#[test]
fn rounded_screen_clips_host_corners_and_propagates_override_to_descendant_drawer() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::ZERO);
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let override_slot = Rc::new(Cell::new(Option::<LocalSignal<Option<DisplayCornerRadii>>>::None));
    let override_cap = Rc::clone(&override_slot);
    let observed = Rc::new(Cell::new(DisplayCornerRadii::ZERO));
    let observed_cap = Rc::clone(&observed);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let override_sig = LocalSignal::new(Some(DisplayCornerRadii::iphone_16_pro()));
        override_cap.set(Some(override_sig));
        let obs = Rc::clone(&observed_cap);
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    RoundedScreen(
                        corners: move || override_sig.get(),
                        inset_px: 12.0,
                        test_id: "sim-screen",
                    ) {
                        Node {
                            Node(style: move || {
                                obs.set(use_display_corner_radii());
                                TypedStyle::new()
                            })
                            Drawer(open: true, test_id: "scoped-drawer") {
                                Text("Inside rounded screen")
                            }
                        }
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let override_sig = override_slot.get().expect("override_sig mounted");

    // 1. RoundedScreen applies 62pt Squircle clip + Overflow::Hidden + 12px uniform padding.
    let screen_node = surface.store().get_by_test_id("sim-screen").unwrap();
    let sc_corners = read_corners(&surface, screen_node);
    assert_eq!(sc_corners, [CornerSpec::new(62.0, CornerKind::Squircle); 4]);
    let sc_vis = surface.store().try_row::<Visual>(screen_node).unwrap();
    assert_eq!(sc_vis.overflow_x(), Overflow::Hidden);
    assert_eq!(sc_vis.overflow_y(), Overflow::Hidden);
    let sc_lay = surface.store().try_row::<Layout>(screen_node).unwrap();
    assert_eq!(sc_lay.padding_top(), Length::points(12.0));
    assert_eq!(sc_lay.padding_left(), Length::points(12.0));

    // 2. Descendant use_display_corner_radii() and Drawer inherit 62pt -> 54pt Squircle!
    assert_eq!(observed.get(), DisplayCornerRadii::iphone_16_pro());
    let drawer_node = surface.store().get_by_test_id("scoped-drawer").unwrap();
    let dr_corners = read_corners(&surface, drawer_node);
    assert_eq!(dr_corners[2], CornerSpec::new(54.0, CornerKind::Squircle));
    assert_eq!(dr_corners[3], CornerSpec::new(54.0, CornerKind::Squircle));

    // 3. Clearing override falls back to live host DisplayCornerRadii (ZERO -> no clip on screen,
    //    24pt fallback on Drawer; updating live host to Android Pixel propagates live!).
    surface.run_in_runtime(|| override_sig.set(None));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let vis_zero = surface.store().try_row::<Visual>(screen_node);
    assert!(
        vis_zero.is_none_or(|v| v.border_shape().is_none()),
        "square screen must not apply clip shape"
    );
    let dr_fallback = read_corners(&surface, drawer_node);
    assert_eq!(dr_fallback[2], CornerSpec::new(24.0, CornerKind::Squircle));

    surface.run_in_runtime(|| traits.set::<DisplayCornerRadii>(DisplayCornerRadii::android_pixel()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let sc_px = read_corners(&surface, screen_node);
    assert_eq!(sc_px, [CornerSpec::new(42.0, CornerKind::Round); 4]);
    let dr_px = read_corners(&surface, drawer_node);
    assert_eq!(dr_px[2], CornerSpec::new(34.0, CornerKind::Round));
}

#[test]
fn floating_drawer_and_rounded_screen_support_glass_and_custom_direction_props() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_15());
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    Drawer(
                        open: true,
                        edge: SheetEdge::Leading,
                        direction: Some(LayoutDirection::Ltr),
                        variant: SheetVariant::Glass,
                        floating: false,
                        test_id: "flush-glass-drawer",
                    ) {
                        Text("Flush glass")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Toggling floating: false produces flush Left sheet with square outer corners!
    let node = surface.store().get_by_test_id("flush-glass-drawer").unwrap();
    let lay = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay.inset_left(), Length::points(0.0));
    assert_eq!(lay.inset_top(), Length::points(0.0));
    assert_eq!(lay.inset_bottom(), Length::points(0.0));
    assert_eq!(lay.height(), Length::percent(100.0));
    let corners = read_corners(&surface, node);
    assert_eq!(corners[0], CornerSpec::SQUARE);
    assert_eq!(corners[3], CornerSpec::SQUARE);
}

#[test]
fn keyboard_lift_clamps_height_below_dynamic_island_and_handles_os_adjusts_resize() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(393.0, 852.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro());
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 59.0, right: 0.0, bottom: 34.0, left: 0.0 });
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    Drawer(
                        open: true,
                        detents: vec![SheetDetent::Full],
                        test_id: "kb-clamped-drawer",
                    ) {
                        Text("Keyboard form")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. iOS soft keyboard (height = 336, win_safe.top = 59, cs.height = 852, inset = 8):
    //    avail_h = 852 - 336 - 59 - 16 = 441px -> both height and max_height clamp to 441px, and
    //    dragging down 10px moves the drawer immediately by 10px (zero 343px dead zone!).
    surface.run_in_runtime(|| {
        traits.set::<KeyboardInsets>(KeyboardInsets::new(336.0, 250, KeyboardInsetFlags::VISIBLE));
    });
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let node = surface.store().get_by_test_id("kb-clamped-drawer").unwrap();
    let lay = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay.inset_bottom(), Length::points(344.0));
    assert_eq!(lay.height(), Length::points(441.0));
    assert_eq!(lay.max_height(), Length::points(441.0));
    let corners = read_corners(&surface, node);
    assert_eq!(corners[2], CornerSpec::new(24.0, CornerKind::Squircle));
    assert_eq!(corners[3], CornerSpec::new(24.0, CornerKind::Squircle));

    let handle = surface.store().get_by_test_id("kb-clamped-drawer-handle").unwrap();
    let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: handle,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 196.0,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(ptr(InteractionEvent::PointerDown, 1_000, 100.0, 1));
    drag.push_pointer(ptr(InteractionEvent::PointerMove, 17_000, 110.0, 1));
    assert!(surface.dispatch_events(drag.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let tf = surface.store().try_row::<Transform>(node).unwrap();
    assert!(
        (tf.translate_y() - 10.0).abs() < 0.25,
        "keyboard-lifted Full drawer must track 1:1 immediately on drag, got translate_y={}",
        tf.translate_y()
    );
    let mut release = EventBatchBuf::new();
    release.push_pointer(ptr(InteractionEvent::PointerMove, 33_000, 100.0, 1));
    release.push_pointer(ptr(InteractionEvent::PointerUp, 50_000, 100.0, 0));
    assert!(surface.dispatch_events(release.as_validated()));
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    // 2. Android adjustResize (kb.visible = true, os_adjusts_resize = true, kb.height = 336.0):
    //    lifts corners to 24pt fallback & zeroes bottom padding without adding bottom offset!
    surface.run_in_runtime(|| {
        traits.set::<ContainerSize>(ContainerSize::new(393.0, 516.0));
        traits.set::<KeyboardInsets>(KeyboardInsets::new(
            336.0,
            250,
            KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
        ));
    });
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let lay_ar = surface.store().try_row::<Layout>(node).unwrap();
    assert_eq!(lay_ar.inset_bottom(), Length::points(8.0));
    assert_eq!(lay_ar.padding_bottom(), Length::points(0.0));
    let corners_ar = read_corners(&surface, node);
    assert_eq!(corners_ar[2], CornerSpec::new(24.0, CornerKind::Squircle));
    assert_eq!(corners_ar[3], CornerSpec::new(24.0, CornerKind::Squircle));
}

#[test]
fn rounded_screen_reactive_square_boundary_floating_bs_no_double_pad_and_nv_style_override() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro());
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 62.0, right: 0.0, bottom: 34.0, left: 0.0 });
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let screen_corners_slot = Rc::new(Cell::new(Option::<LocalSignal<Option<DisplayCornerRadii>>>::None));
    let screen_corners_cap = Rc::clone(&screen_corners_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let screen_corners = LocalSignal::new(Some(DisplayCornerRadii::iphone_16_pro()));
        screen_corners_cap.set(Some(screen_corners));
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    RoundedScreen(
                        corners: move || screen_corners.get(),
                        test_id: "toggle-screen",
                    ) {
                        Text("Screen body")
                    }
                    BottomSheet(
                        open: true,
                        floating: true,
                        inset_px: 8.0,
                        test_id: "mobile-floating-bs",
                    ) {
                        Text("Floating BS")
                    }
                    Drawer(
                        open: true,
                        nv_style: Some(TypedStyle::new().width_px(560.0)),
                        test_id: "custom-width-drawer",
                    ) {
                        Text("Wide drawer")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let screen_corners = screen_corners_slot.get().expect("screen_corners mounted");

    // 1. RoundedScreen toggles iphone_16_pro -> Some(ZERO) -> iphone_16_pro cleanly, emitting
    //    CornerShapeKind::Square when explicitly ZERO so outer 62pt display corners stop leaking!
    let sc = surface.store().get_by_test_id("toggle-screen").unwrap();
    assert_eq!(read_corners(&surface, sc), [CornerSpec::new(62.0, CornerKind::Squircle); 4]);

    surface.run_in_runtime(|| screen_corners.set(Some(DisplayCornerRadii::ZERO)));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let sc_vis_zero = surface.store().try_row::<Visual>(sc).unwrap();
    assert!(sc_vis_zero.border_shape().is_none());
    assert_eq!(sc_vis_zero.corner_shape(), CornerShapeKind::Square);
    assert_eq!(sc_vis_zero.border_radius(), 0.0);
    assert_eq!(sc_vis_zero.overflow_x(), Overflow::Visible);

    surface.run_in_runtime(|| screen_corners.set(Some(DisplayCornerRadii::iphone_16_pro())));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(read_corners(&surface, sc), [CornerSpec::new(62.0, CornerKind::Squircle); 4]);
    assert_eq!(surface.store().try_row::<Visual>(sc).unwrap().overflow_x(), Overflow::Hidden);

    // 2. BottomSheet(floating: true) on mobile has zero theme.spacing.lg double-padding on root.
    let bs = surface.store().get_by_test_id("mobile-floating-bs").unwrap();
    let bs_lay = surface.store().try_row::<Layout>(bs).unwrap();
    assert_eq!(bs_lay.padding_top(), Length::points(0.0));
    assert_eq!(bs_lay.padding_left(), Length::points(0.0));
    assert_eq!(bs_lay.padding_right(), Length::points(0.0));
    assert_eq!(bs_lay.padding_bottom(), Length::points(26.0));

    // 3. Drawer merges caller nv_style AFTER floating defaults so width_px(560.0) wins over width: auto!
    let wide = surface.store().get_by_test_id("custom-width-drawer").unwrap();
    let wide_lay = surface.store().try_row::<Layout>(wide).unwrap();
    assert_eq!(wide_lay.width(), Length::points(560.0));
}

#[test]
fn drawer_fit_content_omits_phantom_safari_travel_and_footer_preserves_top_bar_breathing_and_consumes_insets() {
    const IOS26: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";

    let iphone_bottom = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 635.0,
        large_viewport_height: 735.0,
        viewport_width: 393.0,
        viewport_height: 635.0,
        visual_viewport_height: 635.0,
        ..Default::default()
    });
    assert_eq!(iphone_bottom.extra_toolbar_height(34.0), 94.0);

    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(393.0, 635.0));
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 59.0, right: 0.0, bottom: 34.0, left: 0.0 });
    raw.set::<KeyboardInsets>(KeyboardInsets::new(280.0, 250, KeyboardInsetFlags::NONE));
    raw.set::<BrowserViewportAlignment>(iphone_bottom);
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let detents_slot = Rc::new(Cell::new(Option::<LocalSignal<Vec<SheetDetent>>>::None));
    let detents_cap = Rc::clone(&detents_slot);
    let last_progress = Rc::new(Cell::new(1.0f32));
    let last_prog_cap = Rc::clone(&last_progress);
    let footer_safe = Rc::new(Cell::new(SafeAreaInsets::ZERO));
    let footer_safe_cap = Rc::clone(&footer_safe);
    let footer_kb = Rc::new(Cell::new(KeyboardInsets::default()));
    let footer_kb_cap = Rc::clone(&footer_kb);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let detents_sig = LocalSignal::new(vec![SheetDetent::FitContent]);
        detents_cap.set(Some(detents_sig));
        let prog_cb = Rc::clone(&last_prog_cap);
        let f_safe = Rc::clone(&footer_safe_cap);
        let f_kb = Rc::clone(&footer_kb_cap);
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Drawer(
                        open: true,
                        detents: move || detents_sig.get(),
                        on_progress: move |p: f32| prog_cb.set(p),
                        footer: ChildrenFn::new(move || {
                            let s_cap = Rc::clone(&f_safe);
                            let k_cap = Rc::clone(&f_kb);
                            AnyView::new(
                                Node::new()
                                    .style(move || {
                                        s_cap.set(use_safe_area_insets());
                                        k_cap.set(use_keyboard_insets());
                                        TypedStyle::new()
                                    })
                                    .child(SafeArea::builder().test_id("footer-safe-area").children(AnyView::new(Text("Done"))).build()),
                            )
                        }),
                        test_id: "fit-safari-drawer",
                    ) {
                        Text("Intrinsic body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let detents_sig = detents_slot.get().expect("detents_sig mounted");

    // 1. FitContent under Safari Bottom bar MUST NOT add phantom +94px extra slide travel:
    //    travel = 635 * 0.45 + 8 = 293.75px (not 387.75px!).
    let handle = surface.store().get_by_test_id("fit-safari-drawer-handle").unwrap();
    let drag_by = |surface: &mut ReactiveSurface, headless: &mut HeadlessBackend, frame: u64, dy: f32| {
        let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
            surface: SurfaceId::ROOT,
            node: handle,
            timestamp: TimestampUs(ts),
            event: ev,
            x: 196.0,
            y,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::EMPTY,
            norm: None,
        };
        let mut down = EventBatchBuf::new();
        down.push_pointer(ptr(InteractionEvent::PointerDown, frame * 100_000 + 1_000, 100.0, 1));
        down.push_pointer(ptr(InteractionEvent::PointerMove, frame * 100_000 + 17_000, 100.0 + dy, 1));
        assert!(surface.dispatch_events(down.as_validated()));
        surface.commit_to(FrameId(frame), headless).unwrap();
        let dragged_p = last_progress.get();
        let mut up = EventBatchBuf::new();
        up.push_pointer(ptr(InteractionEvent::PointerMove, frame * 100_000 + 33_000, 100.0, 1));
        up.push_pointer(ptr(InteractionEvent::PointerUp, frame * 100_000 + 50_000, 100.0, 0));
        assert!(surface.dispatch_events(up.as_validated()));
        surface.commit_to(FrameId(frame + 1), headless).unwrap();
        dragged_p
    };

    let fit_travel = 635.0 * 0.45 + 8.0;
    let p_fit_init = drag_by(&mut surface, &mut headless, 2, 100.0);
    assert!(
        (p_fit_init - (1.0 - 100.0 / fit_travel)).abs() < 1e-3,
        "FitContent drawer must omit phantom +94px travel: expected {}, got {p_fit_init}",
        1.0 - 100.0 / fit_travel
    );

    // Switching reactively to Px(300.0) enables +94px travel (402px), and back to FitContent clears it!
    surface.run_in_runtime(|| detents_sig.set(vec![SheetDetent::Px(300.0)]));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    let p_px = drag_by(&mut surface, &mut headless, 5, 100.0);
    assert!(
        (p_px - (1.0 - 100.0 / 402.0)).abs() < 1e-3,
        "Px(300) drawer under Safari Bottom bar must include +94px travel: got {p_px}"
    );
    surface.run_in_runtime(|| detents_sig.set(vec![SheetDetent::FitContent]));
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    let p_fit_react = drag_by(&mut surface, &mut headless, 8, 100.0);
    assert!(
        (p_fit_react - (1.0 - 100.0 / fit_travel)).abs() < 1e-3,
        "reactive switch back to FitContent must clear +94px travel: got {p_fit_react}"
    );

    // 2. Sheet footer consumes SafeAreaInsets (bottom/left/right) and KeyboardInsets so nested
    //    SafeArea widgets inside a drawer footer never double-consume bottom insets.
    assert_eq!(footer_safe.get().bottom, 0.0, "footer must consume bottom SafeAreaInsets");
    assert_eq!(footer_kb.get(), KeyboardInsets::default(), "bottom drawer footer must consume KeyboardInsets");
    let nested_sa = surface.store().get_by_test_id("footer-safe-area").unwrap();
    let nested_lay = surface.store().try_row::<Layout>(nested_sa).unwrap();
    assert_eq!(nested_lay.padding_bottom(), Length::points(0.0));

    // 3. Safari Top-bar & standalone PWA preserve breathing room instead of collapsing to 0px!
    let iphone_top = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 641.0,
        large_viewport_height: 852.0,
        viewport_width: 393.0,
        viewport_height: 749.0,
        visual_viewport_height: 749.0,
        ..Default::default()
    });
    assert_eq!(iphone_top.toolbar_mode, SafariToolbarMode::Top);
    surface.run_in_runtime(|| {
        traits.set::<ContainerSize>(ContainerSize::new(393.0, 749.0));
        traits.set::<BrowserViewportAlignment>(iphone_top);
    });
    surface.commit_to(FrameId(10), &mut headless).unwrap();
    let footer_node = find_by_slot(&surface, "sheet-footer").expect("sheet-footer mounted");
    assert_eq!(
        surface.store().try_row::<Layout>(footer_node).unwrap().padding_bottom(),
        Length::points(Theme::LIGHT.spacing.xs)
    );

    let pwa = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        standalone: true,
        small_viewport_height: 852.0,
        large_viewport_height: 852.0,
        viewport_width: 393.0,
        viewport_height: 852.0,
        visual_viewport_height: 852.0,
        ..Default::default()
    });
    assert!(pwa.is_pwa && pwa.can_render_under_toolbar);
    surface.run_in_runtime(|| {
        traits.set::<SafeAreaInsets>(SafeAreaInsets::ZERO);
        traits.set::<ContainerSize>(ContainerSize::new(393.0, 852.0));
        traits.set::<BrowserViewportAlignment>(pwa);
    });
    surface.commit_to(FrameId(11), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<Layout>(footer_node).unwrap().padding_bottom(),
        Length::points(Theme::LIGHT.spacing.md)
    );
}

#[test]
fn side_drawer_inside_ancestor_safe_area_retains_window_top_and_bottom_clearance() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<DisplayCornerRadii>(DisplayCornerRadii::iphone_16_pro());
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 62.0, right: 0.0, bottom: 34.0, left: 0.0 });
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    SafeArea(edges: SafeAreaEdges::ALL, test_id: "outer-safe") {
                        Drawer(
                            open: true,
                            edge: SheetEdge::Trailing,
                            width_px: 320.0,
                            title: "Side Drawer",
                            test_id: "ios-side-drawer",
                        ) {
                            SafeArea(edges: SafeAreaEdges::ALL, test_id: "drawer-nested-safe") {
                                Text("Drawer item")
                            }
                        }
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Top-layer Trailing Drawer ignores ancestor SafeArea consumption: 62 - 8 = 54pt top clearance
    // (below Dynamic Island & status bar) and 34 - 8 = 26pt bottom clearance (above home bar).
    let drawer = surface.store().get_by_test_id("ios-side-drawer").unwrap();
    let lay = surface.store().try_row::<Layout>(drawer).unwrap();
    assert_eq!(lay.inset_top(), Length::points(8.0));
    assert_eq!(lay.inset_bottom(), Length::points(8.0));
    assert_eq!(lay.inset_right(), Length::points(8.0));
    assert_eq!(lay.padding_top(), Length::points(54.0));
    assert_eq!(lay.padding_bottom(), Length::points(26.0));
    assert_eq!(lay.padding_left(), Length::points(0.0));

    // Nested SafeArea inside the drawer still receives zero consumed insets (no double-padding).
    let nested = surface.store().get_by_test_id("drawer-nested-safe").unwrap();
    let nested_lay = surface.store().try_row::<Layout>(nested).unwrap();
    assert_eq!(nested_lay.padding_top(), Length::points(0.0));
    assert_eq!(nested_lay.padding_bottom(), Length::points(0.0));
}

#[test]
fn glass_sheet_uses_frosted_fallback_when_host_lacks_nv_glass_and_native_glass_when_realized() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(402.0, 874.0));
    raw.set::<RealizedTables>(RealizedTables::from_keys([]));
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    Drawer(
                        open: true,
                        variant: SheetVariant::Glass,
                        test_id: "fallback-glass-drawer",
                    ) {
                        Text("Liquid Glass Drawer")
                    }
                    BottomSheet(
                        open: true,
                        variant: SheetVariant::Glass,
                        test_id: "fallback-glass-bs",
                    ) {
                        Text("Liquid Glass BottomSheet")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Host without `nv.glass` (`realizes == Some(false)`): translucent frosted popover + backdrop
    // blur fallback instead of transparent glass, and no unrendered `nv.glass` row.
    for id in ["fallback-glass-drawer", "fallback-glass-bs"] {
        let node = surface.store().get_by_test_id(id).unwrap();
        let vis = surface.store().try_row::<Visual>(node).unwrap();
        assert!(
            !vis.backdrop_filter().is_none(),
            "{id} must apply backdrop-blur fallback when host lacks nv.glass"
        );
        assert!(
            vis.background().a() > 0,
            "{id} must apply non-transparent frosted background when host lacks nv.glass"
        );
        #[cfg(feature = "glass")]
        assert!(
            surface.store().try_row::<nativeview_glass::Glass>(node).is_none(),
            "{id} must not attach nv.glass when host does not realize it"
        );
    }

    // When the host reports `nv.glass`, both switch reactively to transparent native glass.
    #[cfg(feature = "glass")]
    {
        use nativeview_store::NvTable as _;
        surface.run_in_runtime(|| {
            traits.set::<RealizedTables>(RealizedTables::from_keys([
                nativeview_glass::Glass::DESC.key.0,
            ]));
        });
        surface.commit_to(FrameId(2), &mut headless).unwrap();

        for id in ["fallback-glass-drawer", "fallback-glass-bs"] {
            let node = surface.store().get_by_test_id(id).unwrap();
            let vis = surface.store().try_row::<Visual>(node).unwrap();
            assert_eq!(
                vis.background().a(),
                0,
                "{id} must keep bg-transparent when host realizes nv.glass"
            );
            assert!(
                vis.backdrop_filter().is_none(),
                "{id} must drop CSS backdrop-blur fallback when native nv.glass is active"
            );
            assert!(
                surface.store().try_row::<nativeview_glass::Glass>(node).is_some(),
                "{id} must attach nv.glass when host realizes it"
            );
            let min_expected_r = if id == "fallback-glass-drawer" { 32.0 } else { 16.0 };
            assert!(
                vis.border_radius() >= min_expected_r,
                "{id} must dual-write scalar Visual::BORDER_RADIUS (>= {min_expected_r}px, got {}) for uniform-radius native glass hosts",
                vis.border_radius()
            );
        }
    }
}

#[test]
fn floating_max_extent_cap_stays_active_on_android_adjust_resize_and_narrow_side_drawer() {
    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(393.0, 516.0));
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 59.0, right: 0.0, bottom: 0.0, left: 0.0 });
    raw.set::<KeyboardInsets>(KeyboardInsets::new(
        336.0,
        250,
        KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::OS_ADJUSTS_RESIZE,
    ));
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let side_progress = Rc::new(Cell::new(1.0f32));
    let side_prog_cap = Rc::clone(&side_progress);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sp = Rc::clone(&side_prog_cap);
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::DARK) {
                    Drawer(
                        open: true,
                        detents: vec![SheetDetent::Half, SheetDetent::Full],
                        initial_detent: 1,
                        test_id: "adjust-resize-drawer",
                    ) {
                        Text("Android adjustResize body")
                    }
                    Drawer(
                        open: true,
                        edge: SheetEdge::Trailing,
                        show_handle: Some(true),
                        detents: vec![SheetDetent::Px(320.0)],
                        on_progress: move |p: f32| sp.set(p),
                        test_id: "narrow-side-drawer",
                    ) {
                        Text("Narrow side body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Android adjustResize (`kb_lift_px == 0.0`, height 516, top safe 59, inset 8):
    //    avail = 516 - 59 - 16 = 441px (below uncapped Full = 474.72px). Dragging down 20px must
    //    shrink rendered height immediately to 421px with zero 33.72px dead zone!
    let ar_node = surface.store().get_by_test_id("adjust-resize-drawer").unwrap();
    let ar_lay = surface.store().try_row::<Layout>(ar_node).unwrap();
    assert_eq!(ar_lay.height(), Length::points(441.0));
    assert_eq!(ar_lay.max_height(), Length::points(441.0));

    let ar_handle = surface.store().get_by_test_id("adjust-resize-drawer-handle").unwrap();
    let mk_ptr = |node: NodeId, ev: InteractionEvent, ts: u64, x: f32, y: f32, buttons: u16| {
        PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(ts),
            event: ev,
            x,
            y,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::EMPTY,
            norm: None,
        }
    };
    let mut ar_drag = EventBatchBuf::new();
    ar_drag.push_pointer(mk_ptr(ar_handle, InteractionEvent::PointerDown, 1_000, 196.0, 100.0, 1));
    ar_drag.push_pointer(mk_ptr(ar_handle, InteractionEvent::PointerMove, 17_000, 196.0, 120.0, 1));
    assert!(surface.dispatch_events(ar_drag.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<Layout>(ar_node).unwrap().height(),
        Length::points(421.0),
        "Android adjustResize Full drawer must shrink 1:1 from 441px to 421px with zero dead zone"
    );
    let mut ar_release = EventBatchBuf::new();
    ar_release.push_pointer(mk_ptr(ar_handle, InteractionEvent::PointerMove, 33_000, 196.0, 100.0, 1));
    ar_release.push_pointer(mk_ptr(ar_handle, InteractionEvent::PointerUp, 50_000, 196.0, 100.0, 0));
    assert!(surface.dispatch_events(ar_release.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    // 2. Narrow-viewport floating side drawer (width 320, inset 8 -> avail 304px < Px(320)):
    //    both rendered width and SheetState dismiss travel (304 + 8 = 312px) reflect the cap.
    surface.run_in_runtime(|| {
        traits.set::<ContainerSize>(ContainerSize::new(320.0, 640.0));
        traits.set::<SafeAreaInsets>(SafeAreaInsets::ZERO);
        traits.set::<KeyboardInsets>(KeyboardInsets::default());
    });
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    let side_node = surface.store().get_by_test_id("narrow-side-drawer").unwrap();
    let side_lay = surface.store().try_row::<Layout>(side_node).unwrap();
    assert_eq!(side_lay.width(), Length::points(304.0));
    assert_eq!(side_lay.max_width(), Length::points(304.0));

    let side_handle = surface.store().get_by_test_id("narrow-side-drawer-handle").unwrap();
    let mut side_drag = EventBatchBuf::new();
    side_drag.push_pointer(mk_ptr(side_handle, InteractionEvent::PointerDown, 100_000, 50.0, 320.0, 1));
    side_drag.push_pointer(mk_ptr(side_handle, InteractionEvent::PointerMove, 117_000, 150.0, 320.0, 1));
    assert!(surface.dispatch_events(side_drag.as_validated()));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let expected_progress = 1.0 - 100.0 / 312.0;
    assert!(
        (side_progress.get() - expected_progress).abs() < 1e-3,
        "narrow floating side drawer must cap SheetState travel to 312px: expected {expected_progress}, got {}",
        side_progress.get()
    );
}

#[test]
fn safari_under_toolbar_footer_keeps_spacing_sm_horizontal_floor_with_large_inset() {
    const IOS26: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.5 Mobile/15E148 Safari/604.1";

    let iphone_bottom = infer_browser_viewport_alignment(SafariViewportInput {
        user_agent: IOS26,
        screen_width: 393.0,
        screen_height: 852.0,
        dpr: 3.0,
        max_touch_points: 5,
        portrait: true,
        small_viewport_height: 635.0,
        large_viewport_height: 735.0,
        viewport_width: 393.0,
        viewport_height: 635.0,
        visual_viewport_height: 635.0,
        ..Default::default()
    });
    assert!(iphone_bottom.can_render_under_toolbar);
    assert_eq!(iphone_bottom.footer_horizontal_insets(36.0), (0.0, 0.0));

    let mut raw = TraitStore::new();
    raw.set::<ContainerSize>(ContainerSize::new(393.0, 635.0));
    raw.set::<SafeAreaInsets>(SafeAreaInsets { top: 0.0, right: 0.0, bottom: 34.0, left: 0.0 });
    raw.set::<BrowserViewportAlignment>(iphone_bottom);
    let traits = ReactiveTraitStore::new_root(raw);
    let mount_traits = traits.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            mount_traits,
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    Drawer(
                        open: true,
                        inset_px: 36.0,
                        under_toolbar: true,
                        detents: vec![SheetDetent::Px(300.0)],
                        footer: ChildrenFn::new(|| AnyView::new(Text("Done"))),
                        test_id: "large-inset-safari-drawer",
                    ) {
                        Text("Large inset body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let footer_node = find_by_slot(&surface, "sheet-footer").expect("sheet-footer mounted");
    let footer_lay = surface.store().try_row::<Layout>(footer_node).unwrap();
    assert_eq!(footer_lay.padding_left(), Length::points(Theme::LIGHT.spacing.sm));
    assert_eq!(footer_lay.padding_right(), Length::points(Theme::LIGHT.spacing.sm));
}
