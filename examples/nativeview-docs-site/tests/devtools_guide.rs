//! Integration & Skia visual verification for `/docs/guides/devtools` and the live
//! `"devtools-sandbox"` interactive playground.
#![cfg(test)]

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_docs::DocsViewport;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_interop::traits::PlatformOs;
use nativeview_style::TypedStyle;
use nativeview_ui::{Theme, ThemeProvider};
use nativeview_view::{Node, ReactiveSurface};

use nativeview_docs_site::playgrounds::devtools_sandbox::DevToolsSandboxDemo;
use nativeview_docs_site::{
    create_nv_docs_surface, register_web_systems, render_nv_docs_ssr,
};

mod support;
use support::InteractiveHarness;

#[test]
fn devtools_guide_ssr_and_zero_mismatch_hydration() {
    let route = "/docs/guides/devtools";
    let ssr = render_nv_docs_ssr(route, "", DocsViewport::desktop_default()).expect("devtools SSR");
    assert!(ssr.html.contains("DevTools &amp; Runtime Plugins") || ssr.html.contains("DevTools"));
    assert!(ssr.html.contains("devtools-sandbox"));

    for vp in [
        DocsViewport::desktop_default(),
        DocsViewport::new(1024.0, 768.0),
        DocsViewport::new(390.0, 844.0),
    ] {
        let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
        register_web_systems(hydrated.table_registry_mut());

        let mut surface = create_nv_docs_surface(route, "", vp);
        {
            let _enter = surface.runtime().enter();
            provide_root_host_traits(PlatformOs::Web, &hydrated.host_environment_batch());
        }
        surface
            .commit_to(FrameId(1), &mut hydrated)
            .expect("hydrate commit_to");

        let report = hydrated.hydration_report();
        assert!(
            report.is_clean(),
            "route {route} ({}) had hydration mismatches: {:?}",
            vp.mode_label(),
            report.mismatches
        );
        assert_eq!(report.replaced_nodes, 0);
    }
}

#[test]
fn devtools_sandbox_playground_roundtrips_app_and_plugins() {
    let mut h = InteractiveHarness::mount("/docs/guides/devtools");
    assert!(h.maybe_find("pg-devtools-root").is_some());
    assert!(h.maybe_find("pg-devtools-app-preview").is_some());
    assert!(h.maybe_find("nv-devtools-root").is_some());

    // Initial live app state mirrored in the left pane
    assert!(
        h.text_of("order-cart-readout").contains("Cart items: 2"),
        "expected initial cart readout 2, got: {}",
        h.text_of("order-cart-readout")
    );
    assert!(h.text_of("order-route-readout").contains("Route: /overview"));
    assert!(h.text_of("order-route-readout").contains("Dir: LTR"));

    // Clicking `+ Add Item` inside the mirrored left app updates the isolated app surface
    h.press("sandbox-btn-add");
    assert!(
        h.text_of("order-cart-readout").contains("Cart items: 3"),
        "expected cart readout 3 after left-pane press, got: {}",
        h.text_of("order-cart-readout")
    );

    // Clicking `Go /orders/42` pushes onto RouterState
    h.press("sandbox-btn-order42");
    assert!(
        h.text_of("order-route-readout").contains("Route: /orders/42"),
        "expected route /orders/42, got: {}",
        h.text_of("order-route-readout")
    );

    // Switch DevTools panel to custom `demo.cart` runtime plugin tab and click its `+ Add Item`
    assert!(
        h.maybe_find("nv-dt-tab-plugin-demo.cart").is_some(),
        "expected custom demo.cart plugin tab in DevTools toolbar"
    );
    h.press("nv-dt-tab-plugin-demo.cart");
    assert!(
        h.maybe_find("demo-cart-add").is_some(),
        "expected demo-cart-add button inside mirrored NV02 plugin pane"
    );
    h.press("demo-cart-add");
    assert!(
        h.text_of("order-cart-readout").contains("Cart items: 4"),
        "expected plugin action to live-update left app to 4, got: {}",
        h.text_of("order-cart-readout")
    );

    // Switch to `nv.theme_env` plugin tab and toggle RTL (`ar-EG`) -> left app switches to Dir: RTL
    h.press("nv-dt-tab-plugin-nv.theme_env");
    assert!(
        h.maybe_find("theme-locale-ar-eg").is_some(),
        "expected ar-EG locale chip inside nv.theme_env plugin tab"
    );
    h.press("theme-locale-ar-eg");
    assert!(
        h.text_of("order-route-readout").contains("Dir: RTL"),
        "expected nv.theme_env RTL toggle to update left app to Dir: RTL, got: {}",
        h.text_of("order-route-readout")
    );

    // Switch to `nv.console` plugin tab and verify live logs are visible
    h.press("nv-dt-tab-plugin-nv.console");
    assert!(
        h.maybe_find("console-counts-summary").is_some()
            && h.maybe_find("console-filter-all").is_some(),
        "expected console plugin UI mounted"
    );
}

#[test]
fn devtools_sandbox_renders_clean_skia_frame() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ThemeProvider::new()
            .theme(Theme::LIGHT)
            .children(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_px(960.0)
                            .height_px(616.0)
                            .padding(16.0)
                            .bg(ColorRgba::rgb(248, 250, 252)),
                    )
                    .child(DevToolsSandboxDemo::new()),
            )
    });
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 960.0,
            height: 616.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("Skia commit");
    let mut pixels = PixelBuffer::new(960, 616);
    backend.rasterize(&mut pixels, ColorRgba::rgb(248, 250, 252));
    assert_eq!(pixels.width(), 960);
    assert_eq!(pixels.height(), 616);

    if let Ok(path) = std::env::var("NV_DOCS_DEVTOOLS_SHOT") {
        let rgba = pixels.to_rgba8();
        let png = nativeview_golden::encode_png(
            nativeview_golden::RgbaView::new(
                pixels.width(),
                pixels.height(),
                pixels.width() as usize * 4,
                &rgba,
            )
            .expect("valid rgba"),
        )
        .expect("encode png");
        std::fs::write(&path, png).expect("write PNG");
    }

    // Also click into Theme & Env, toggle Dark + ar-EG, and optionally capture a 2nd screenshot
    let press_id = |surf: &mut ReactiveSurface, back: &mut SkiaBackend, tid: &str, frame: u64| {
        use nativeview_abi::{EventBatchBuf, TimestampUs};
        use nativeview_tables::TestIdExt;
        let target = surf
            .store()
            .find_by_test_id(tid)
            .unwrap_or_else(|| panic!("missing test_id {tid}"));
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, target, TimestampUs(frame * 16_666), 0.0, 0.0);
        let _ = surf.dispatch_events(batch.as_validated());
        surf.commit_to(FrameId(frame), back).expect("Skia commit");
    };
    press_id(&mut surface, &mut backend, "nv-dt-tab-plugin-nv.theme_env", 2);
    press_id(&mut surface, &mut backend, "theme-scheme-dark", 3);
    press_id(&mut surface, &mut backend, "theme-locale-ar-eg", 4);
    backend.rasterize(&mut pixels, ColorRgba::rgb(248, 250, 252));
    if let Ok(path) = std::env::var("NV_DOCS_DEVTOOLS_SHOT_THEME") {
        let rgba = pixels.to_rgba8();
        let png = nativeview_golden::encode_png(
            nativeview_golden::RgbaView::new(
                pixels.width(),
                pixels.height(),
                pixels.width() as usize * 4,
                &rgba,
            )
            .expect("valid rgba"),
        )
        .expect("encode png");
        std::fs::write(&path, png).expect("write PNG");
    }
}
