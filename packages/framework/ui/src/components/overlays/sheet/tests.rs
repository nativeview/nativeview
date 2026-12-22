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
