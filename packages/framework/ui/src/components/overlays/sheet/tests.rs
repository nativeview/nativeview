use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::Length;
use nativeview_tables::tables::{
    Accessibility, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
};
use nativeview_tables::TestIdExt;
use nativeview_view::{view, Node, ReactiveSurface, Text};
use nativeview_web_html_web::register_web_html_systems;

use super::{PresenterEffectConfig, Sheet, SheetDetent, SheetEdge, SheetPresenter, SheetVariant};
use crate::theme::{Polarity, Skin, TenantBrand, Theme, ThemeProvider};

#[test]
fn sheet_emits_fixed_side_anchored_modal_dialog_and_closes_on_escape() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(true);
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                Sheet(
                    open: open,
                    edge: SheetEdge::Leading,
                    width_px: 300.0,
                    title: "Navigation",
                    close_label: "Close",
                    test_id: "test-sheet",
                    on_close: move |()| open.set(false),
                ) {
                    Text("Drawer content")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let sheet_id = surface
        .store()
        .find_by_test_id("test-sheet")
        .expect("sheet mounted");
    let layout = surface
        .store()
        .try_row::<Layout>(sheet_id)
        .expect("layout row");
    assert_eq!(layout.position(), Position::Fixed);
    assert_eq!(layout.inset_top(), Length::points(0.0));
    assert_eq!(layout.inset_bottom(), Length::points(0.0));
    assert_eq!(layout.inset_left(), Length::points(0.0));
    assert!(layout.inset_right().is_auto());
    assert_eq!(layout.width(), Length::points(300.0));
    assert_eq!(layout.max_width(), Length::percent(88.0));
    assert_eq!(layout.height(), Length::percent(100.0));

    let ov = surface
        .store()
        .try_row::<Overlay>(sheet_id)
        .expect("overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Modal);
    assert!(ov.options().contains(OverlayFlags::OPEN));
    assert!(ov.options().contains(OverlayFlags::BACKDROP_SCRIM));

    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    web.commit(surface.store(), surface.last_changes()).unwrap();
    let ssr = web.render_ssr(surface.store());
    assert!(
        ssr.html.contains("<dialog "),
        "expected semantic <dialog>: {}",
        ssr.html
    );
    assert!(
        ssr.html.contains("closedby=\"any\""),
        "expected closedby=any: {}",
        ssr.html
    );
    assert!(
        ssr.html.contains("data-sheet-side=\"left\""),
        "expected side attr: {}",
        ssr.html
    );
    assert!(
        !ssr.style_css.contains("inset:16px;margin:auto;"),
        "side sheet must not get centered modal fallback"
    );

    let close_btn = surface
        .store()
        .find_by_test_id("test-sheet-close")
        .expect("close button");
    let close_a11y = surface
        .store()
        .try_row::<Accessibility>(close_btn)
        .expect("close a11y");
    assert_eq!(close_a11y.label(), "Close");

    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: sheet_id, timestamp: TimestampUs(1000), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 27 });
    let mut close = EventBatchBuf::new();
    let mut results = Vec::new();
    assert!(headless.scene().dispatch_routing_close_request(
        batch.as_validated(),
        &mut close,
        |ev| {
            let r = nativeview_abi::DispatchResult::new(
                surface.dispatch_events(ev),
                surface.take_close_request(),
            );
            results.push(r);
            r
        },
    ));
    assert!(
        results[0].is_close_request(),
        "unconsumed Escape is a close request"
    );
    assert_eq!(results.len(), 2, "the open sheet owns the close request");
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("test-sheet").is_none());
}

#[test]
fn sheet_close_button_supports_custom_a11y_label_and_enter_keydown() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(true);
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                Sheet(
                    open: open,
                    edge: SheetEdge::Trailing,
                    close_label: "×",
                    close_accessibility_label: "Dismiss navigation drawer",
                    test_id: "right-sheet",
                    on_close: move |()| open.set(false),
                ) {
                    Text("Right drawer")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let close_btn = surface
        .store()
        .find_by_test_id("right-sheet-close")
        .expect("close btn");
    let close_a11y = surface
        .store()
        .try_row::<Accessibility>(close_btn)
        .expect("close a11y");
    assert_eq!(close_a11y.label(), "Dismiss navigation drawer");

    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: close_btn, timestamp: TimestampUs(2000), key: "Enter", code: "Enter", flags: EventFlags::EMPTY, key_code: 13 });
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("right-sheet").is_none());
}

#[test]
fn dialog_keep_mounted_clearing_previous_focus_clears_overlay_return_focus_id() {
    use crate::components::overlays::Dialog;
    use nativeview_web_html::HtmlDataAttrs;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let prev = LocalSignal::new(Some("trigger-btn".to_owned()));
        let clear_btn = Node::new()
            .test_id("clear-prev")
            .on_press(move |_| prev.set(None))
            .child(Text("Clear"));
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                {clear_btn}
                Dialog(
                    open: true,
                    keep_mounted: true,
                    previous_focus: prev.read_only(),
                    test_id: "km-dialog",
                ) {
                    "Body"
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let dlg = surface
        .store()
        .find_by_test_id("km-dialog")
        .expect("dialog");
    assert!(
        !surface.store().has::<HtmlDataAttrs>(dlg),
        "Dialog must not attach Web-only HtmlDataAttrs for return focus"
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Overlay>(dlg)
            .map(|o| o.return_focus_id()),
        Some("trigger-btn"),
    );

    let clear_btn = surface
        .store()
        .find_by_test_id("clear-prev")
        .expect("clear-prev");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, clear_btn, TimestampUs(100), 1.0, 1.0);
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let dlg = surface
        .store()
        .find_by_test_id("km-dialog")
        .expect("dialog still mounted");
    assert_eq!(
        surface
            .store()
            .try_row::<Overlay>(dlg)
            .map(|o| o.return_focus_id()),
        Some(""),
        "clearing previous_focus on keep_mounted Dialog must clear Overlay::return_focus_id"
    );
}

#[test]
fn sheet_presenter_applies_scale_corners_blur_and_flips_leading_edge_in_rtl() {
    use nativeview_tables::tables::{Transform, Visual};
    use nativeview_tables::LayoutDirection;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(true);
        let dir = LocalSignal::new(LayoutDirection::Rtl);
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                SheetPresenter(
                    test_id: "presenter-surface",
                    effect: PresenterEffectConfig::blurred(8.0),
                ) {
                    Node {
                        Text("Underlying screen")
                        Sheet(
                            open: open,
                            edge: SheetEdge::Leading,
                            direction: move || Some(dir.get()),
                            variant: SheetVariant::Glass,
                            detents: vec![SheetDetent::Px(320.0)],
                            test_id: "rtl-leading-sheet",
                            on_close: move |()| open.set(false),
                        ) {
                            Text("RTL Leading sheet")
                        }
                    }
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Leading in RTL anchors physically to the Right edge!
    let sheet_id = surface
        .store()
        .find_by_test_id("rtl-leading-sheet")
        .expect("sheet mounted");
    let layout = surface.store().try_row::<Layout>(sheet_id).expect("layout");
    assert_eq!(layout.inset_right(), Length::points(0.0));
    assert!(layout.inset_left().is_auto());
    assert_eq!(layout.width(), Length::points(320.0));

    // SheetPresenter surface must receive scale(0.94), corner radius 16px, and blur filter!
    let pres_id = surface
        .store()
        .find_by_test_id("presenter-surface")
        .expect("presenter surface");
    let tf = surface
        .store()
        .try_row::<Transform>(pres_id)
        .expect("presenter transform row");
    assert!((tf.scale_x() - 0.94).abs() < 1e-3, "scale_x={}", tf.scale_x());
    assert!(tf.translate_x() < 0.0, "right-anchored RTL leading sheet pushes presenter left");
    let vis = surface
        .store()
        .try_row::<Visual>(pres_id)
        .expect("presenter visual row");
    assert!((vis.border_radius() - 16.0).abs() < 1e-2);
    assert!(!vis.filter().is_none(), "blurred presenter must attach Visual::filter");
}

#[test]
fn docked_sheet_layer1_hides_source_and_handles_dock_custom_event() {
    use nativeview_tables::tables::{
        HeroTransitionMode, OverlayPresentation, SharedTransition, SharedTransitionRole, Visibility,
    };

    use super::{use_sheet_dock, SheetDock};

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(true);
        let dock = use_sheet_dock("compose-draft");
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                SheetPresenter(test_id: "dock-l1-presenter") {
                    Node {
                        SheetDock(
                            dock: dock,
                            test_id: "compose-dock-bar",
                            on_press: move |()| open.set(true),
                        ) {
                            Text("New Message")
                        }
                        Sheet(
                            open: open,
                            edge: SheetEdge::Bottom,
                            dock: dock,
                            title: "New Message",
                            test_id: "compose-sheet",
                            on_dock: move |()| open.set(false),
                            on_close: move |()| open.set(false),
                        ) {
                            Text("Draft body")
                        }
                    }
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Dock bar emits SharedTransition::Element and stays hidden (layout-intact) while Layer 1 sheet is open.
    let dock_id = surface.store().find_by_test_id("compose-dock-bar").expect("dock bar");
    let dock_st = surface
        .store()
        .try_row::<SharedTransition>(dock_id)
        .expect("dock SharedTransition");
    assert_eq!(dock_st.tag(), "compose-draft");
    assert_eq!(dock_st.role(), SharedTransitionRole::Element);
    assert_eq!(dock_st.mode(), HeroTransitionMode::Native);
    assert_eq!(
        surface.store().try_row::<nativeview_tables::tables::Visual>(dock_id).map(|v| v.visibility()),
        Some(Visibility::Hidden),
        "Layer 1 must hide dock source while sheet is open"
    );

    // Without NV_HOST_CAP_NATIVE_DOCKED_SHEET, Sheet stays Inline with no SheetDestination row.
    let sheet_id = surface.store().find_by_test_id("compose-sheet").expect("sheet");
    assert_eq!(
        surface.store().try_row::<Overlay>(sheet_id).map(|o| o.presentation()),
        Some(OverlayPresentation::Inline)
    );
    assert!(surface.store().try_row::<SharedTransition>(sheet_id).is_none());

    // Dispatching "dock" custom event minimizes the sheet and restores dock visibility.
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(100), "dock", &[]);
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert!(surface.store().find_by_test_id("compose-sheet").is_none());
    assert_ne!(
        surface.store().try_row::<nativeview_tables::tables::Visual>(dock_id).map(|v| v.visibility()),
        Some(Visibility::Hidden),
        "dock bar must become visible again once sheet docks"
    );
}

#[test]
fn docked_sheet_layer2_activates_native_destination_when_host_advertises_cap() {
    use nativeview_abi::NV_HOST_CAP_NATIVE_DOCKED_SHEET;
    use nativeview_interop::traits::RealizedTables;
    use nativeview_tables::tables::{
        HeroTransitionMode, OverlayPresentation, SharedTransition, SharedTransitionRole, Transform,
        Visibility,
    };
    use nativeview_view::TraitValueScope;

    use super::{use_sheet_dock, SheetDock};

    let run = |mode: HeroTransitionMode| {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let open = Signal::new(true);
            let dock = use_sheet_dock("ios-mail-draft");
            TraitValueScope::<RealizedTables, _>::new(
                || RealizedTables::from_keys([NV_HOST_CAP_NATIVE_DOCKED_SHEET.0]),
                view! {
                    ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                        SheetPresenter(test_id: "ios-presenter") {
                            Node {
                                SheetDock(dock: dock, test_id: "ios-dock") {
                                    Text("New Message")
                                }
                                Sheet(
                                    open: open,
                                    edge: SheetEdge::Bottom,
                                    dock: dock,
                                    transition_mode: mode,
                                    title: "New Message",
                                    test_id: "ios-sheet",
                                    on_dock: move |()| open.set(false),
                                ) {
                                    Text("Body")
                                }
                            }
                        }
                    }
                },
            )
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        surface
    };

    // Native mode on iOS-capable host: SheetDestination + OverlayPresentation::Native + no duplicate presenter scale.
    let native_surface = run(HeroTransitionMode::Native);
    let sheet_id = native_surface.store().find_by_test_id("ios-sheet").expect("sheet");
    let st = native_surface
        .store()
        .try_row::<SharedTransition>(sheet_id)
        .expect("native SheetDestination row");
    assert_eq!(st.tag(), "ios-mail-draft");
    assert_eq!(st.role(), SharedTransitionRole::SheetDestination);
    assert_eq!(st.mode(), HeroTransitionMode::Native);
    assert_eq!(
        native_surface.store().try_row::<Overlay>(sheet_id).map(|o| o.presentation()),
        Some(OverlayPresentation::Native)
    );
    let handle_id = native_surface
        .store()
        .find_by_test_id("ios-sheet-handle")
        .expect("Layer 2 native sheet renders unified decorative grabber aligned with SheetDock");
    let handle_inter = native_surface
        .store()
        .try_row::<nativeview_tables::tables::Interaction>(handle_id)
        .expect("Layer 2 native grabber writes pointer-events: none into Interaction");
    assert!(
        handle_inter.listeners().is_empty()
            && handle_inter.capture_mode() == nativeview_tables::tables::PointerCaptureMode::None,
        "Layer 2 native grabber must stay non-capturing so UIKit owns native sheet dragging"
    );
    assert_eq!(
        handle_inter.pointer_events(),
        Some(nativeview_tables::tables::PointerEvents::None),
        "Layer 2 native grabber must be pointer-events: none"
    );
    assert_eq!(
        native_surface
            .store()
            .try_row::<nativeview_tables::tables::Accessibility>(handle_id)
            .map(|a| a.hidden()),
        Some(true),
        "Layer 2 native grabber must be aria-hidden"
    );
    assert_eq!(
        native_surface
            .store()
            .try_row::<nativeview_tables::tables::Visual>(sheet_id)
            .map(|v| v.border_width()),
        Some(0.0),
        "Layer 2 native sheet must strip duplicate Layer 1 outer border"
    );
    let pres_id = native_surface.store().find_by_test_id("ios-presenter").expect("presenter");
    assert!(
        native_surface.store().try_row::<Transform>(pres_id).is_none(),
        "Layer 2 defers card scaling to UIKit UISheetPresentationController"
    );
    let dock_id = native_surface.store().find_by_test_id("ios-dock").expect("dock");
    assert_ne!(
        native_surface.store().try_row::<nativeview_tables::tables::Visual>(dock_id).map(|v| v.visibility()),
        Some(Visibility::Hidden),
        "Layer 2 lets UIKit transition coordinate source view visibility"
    );

    // Explicit CrossPlatform opt-out falls back to Layer 1 even when host advertises the SPI cap.
    let xp_surface = run(HeroTransitionMode::CrossPlatform);
    let xp_sheet = xp_surface.store().find_by_test_id("ios-sheet").expect("sheet");
    assert!(xp_surface.store().try_row::<SharedTransition>(xp_sheet).is_none());
    assert_eq!(
        xp_surface.store().try_row::<Overlay>(xp_sheet).map(|o| o.presentation()),
        Some(OverlayPresentation::Inline)
    );
    let xp_pres = xp_surface.store().find_by_test_id("ios-presenter").expect("presenter");
    assert!(
        xp_surface.store().try_row::<Transform>(xp_pres).is_some(),
        "CrossPlatform opt-out restores Layer 1 SheetPresenter scaling"
    );

    // Non-Bottom dockable edges stay Layer 1 even when the host advertises native bottom sheets.
    let mut side_surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(true);
        let dock = use_sheet_dock("ios-side-dock");
        TraitValueScope::<RealizedTables, _>::new(
            || RealizedTables::from_keys([NV_HOST_CAP_NATIVE_DOCKED_SHEET.0]),
            view! {
                ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                    SheetDock(dock: dock, test_id: "ios-side-dock-bar") { Text("Dock") }
                    Sheet(
                        open: open,
                        edge: SheetEdge::Leading,
                        dock: dock,
                        title: "Side",
                        test_id: "ios-side-sheet",
                    ) {
                        Text("Side body")
                    }
                }
            },
        )
    });
    let mut headless = HeadlessBackend::new();
    side_surface.commit_to(FrameId(1), &mut headless).unwrap();
    let side_id = side_surface.store().find_by_test_id("ios-side-sheet").expect("side sheet");
    assert_eq!(
        side_surface.store().try_row::<Overlay>(side_id).map(|o| o.presentation()),
        Some(OverlayPresentation::Inline),
        "non-Bottom edges must never be hijacked into bottom UIKit page sheets"
    );
    assert!(side_surface.store().try_row::<SharedTransition>(side_id).is_none());
}

#[test]
fn floating_sheet_dock_emits_manual_popover_overlay_and_bottom_lip_geometry() {
    use nativeview_web_html::{HtmlSemantics, PopoverMode};

    use super::{use_sheet_dock, SheetDock};

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let dock = use_sheet_dock("floating-lip-draft");
        view! {
            ThemeProvider(theme: Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS)) {
                SheetDock(dock: dock, floating: true, test_id: "floating-dock") {
                    Text("New Message")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let dock_id = surface.store().find_by_test_id("floating-dock").expect("floating dock");
    let ov = surface.store().try_row::<Overlay>(dock_id).expect("overlay row");
    assert_eq!(ov.layer(), OverlayLayer::Popover);
    assert!(ov.options().contains(OverlayFlags::OPEN));
    assert!(ov.options().contains(OverlayFlags::MANUAL));
    assert_eq!(
        surface.store().try_row::<HtmlSemantics>(dock_id).and_then(|h| h.popover()),
        Some(PopoverMode::Manual)
    );
    let layout = surface.store().try_row::<Layout>(dock_id).expect("layout row");
    assert_eq!(layout.position(), Position::Fixed);
    assert_eq!(layout.inset_bottom(), Length::points(0.0));
    let vis = surface.store().try_row::<nativeview_tables::tables::Visual>(dock_id).expect("visual");
    assert_eq!(vis.z_index(), Some(crate::theme::Layer::Drawer.z()));
    // Floating dock renders its built-in grabber bar and content children by default.
    assert!(
        surface.store().children(dock_id).len() >= 2,
        "floating SheetDock must mount grabber and content slots"
    );
}

#[test]
fn sheet_dock_metrics_derive_from_theme_and_drag_up_opens_linked_sheet() {
    use nativeview_abi::{InteractionEvent, PointerEventInput, NV_POINTER_TYPE_TOUCH};

    use super::{use_sheet_dock, SheetDock, SheetDockMetrics};

    // Metrics derive cleanly from Light, Dark, and High-Contrast themes without magic literals.
    let light_m = SheetDockMetrics::from_theme(&Theme::LIGHT);
    let dark_m = SheetDockMetrics::from_theme(&Theme::DARK);
    let hc_m = SheetDockMetrics::from_theme(&Theme::HIGH_CONTRAST_DARK);
    assert_eq!(light_m.z_index, crate::theme::Layer::Drawer.z());
    assert!(light_m.ambient_shadow.is_some());
    assert!(dark_m.ambient_shadow.is_some());
    assert!(hc_m.ambient_shadow.is_none(), "HC theme must stay flat with zero shadows");
    assert!(!light_m.is_wide(390.0));
    assert!(light_m.is_wide(1200.0));

    // Dragging UP on a docked SheetDock scrubs the linked Sheet open 1:1 and commits open past threshold.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = Signal::new(false);
        let dock = use_sheet_dock("drag-up-draft");
        dock.set_docked(true);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                SheetDock(
                    dock: dock,
                    floating: true,
                    test_id: "drag-up-dock",
                    on_press: move |()| open.set(true),
                ) {
                    Text("Draft")
                }
                Sheet(
                    open: open,
                    edge: SheetEdge::Bottom,
                    dock: dock,
                    detents: vec![SheetDetent::Full],
                    viewport_extent: 800.0,
                    test_id: "drag-up-sheet",
                    on_open_change: move |next: bool| open.set(next),
                ) {
                    Text("Compose body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("drag-up-sheet").is_none());

    let dock_id = surface.store().find_by_test_id("drag-up-dock").expect("dock mounted");
    let mut batch = EventBatchBuf::new();
    let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: dock_id,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 200.0,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    batch.push_pointer(ptr(InteractionEvent::PointerDown, 1_000, 770.0, 1));
    batch.push_pointer(ptr(InteractionEvent::PointerMove, 17_000, 740.0, 1));
    batch.push_pointer(ptr(InteractionEvent::PointerMove, 33_000, 520.0, 1));
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    // Mid-drag: sheet is mounted and tracking 1:1 while dock stays alive at opacity 0.0 (not visibility:hidden).
    assert!(
        surface.store().find_by_test_id("drag-up-sheet").is_some(),
        "dragging up on SheetDock must immediately mount the linked Sheet"
    );
    let dock_vis = surface
        .store()
        .try_row::<nativeview_tables::tables::Visual>(dock_id)
        .expect("dock visual");
    assert_eq!(dock_vis.opacity(), 0.0, "active drag-up hides dock via opacity 0 to preserve pointer capture");

    // Release past threshold commits the sheet open.
    let mut end = EventBatchBuf::new();
    end.push_pointer(ptr(InteractionEvent::PointerUp, 50_000, 500.0, 0));
    assert!(surface.dispatch_events(end.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(
        surface.store().find_by_test_id("drag-up-sheet").is_some(),
        "releasing drag-up past threshold must keep Sheet open"
    );
}
