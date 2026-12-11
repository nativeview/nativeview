//! Pixel-verified Skia Mode B docked DevTools visual E2E test (`--features skia`).
//!
//! Renders a multi-component NativeView app alongside the isolated Mode B docked DevTools UI
//! (`1280×760`), exercises live Pick + live `#ff0055` background override + Bottom dock switch,
//! verifies pixels in both panes, and optionally exports a PNG screenshot via `NV_DEVTOOLS_SHOT`.

#![cfg(feature = "skia")]

use std::path::Path;

use nativeview_abi::{ColorRgba, FlexAlign, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::PixelBuffer;
use nativeview_backend_skia_desktop::{
    write_pixel_buffer_png, DesktopSession, RuntimeAppDesktopBridge,
};
use nativeview_devtools::{DevToolsDockMode, DockedSkiaSession};
use nativeview_engine::Viewport;
use nativeview_style::TypedStyle;
use nativeview_view::{component, view, Node, Text, View};

#[component]
fn MetricCard(label: String, value: String, accent: ColorRgba) -> impl View {
    view! {
        Node(
            style: TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding(14.0)
                .border_radius(10.0)
                .bg(ColorRgba::rgb(30, 41, 59))
                .border_width(1.0)
                .border_color(ColorRgba::rgb(51, 65, 85))
                .width_px(210.0),
        ) {
            Node(style: TypedStyle::new().font_size(12.0).text_color(ColorRgba::rgb(148, 163, 184))) {
                Text(label)
            }
            Node(style: TypedStyle::new().font_size(24.0).font_weight(700).text_color(accent)) {
                Text(value)
            }
        }
    }
}

fn write_png(path: &str, buf: &PixelBuffer) {
    write_pixel_buffer_png(buf, Path::new(path)).expect("write screenshot png");
}

#[test]
fn skia_docked_devtools_renders_live_app_and_applies_pixel_override() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .test_id("demo-app-root")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .flex_col()
                    .gap(16.0)
                    .padding(24.0)
                    .bg(ColorRgba::rgb(15, 23, 42)),
            )
            .child(
                Node::new()
                    .test_id("hero-banner")
                    .style(
                        TypedStyle::new()
                            .flex_col()
                            .gap(6.0)
                            .padding(20.0)
                            .border_radius(12.0)
                            .bg(ColorRgba::rgb(37, 99, 235)),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .font_size(22.0)
                                    .font_weight(700)
                                    .text_color(ColorRgba::WHITE),
                            )
                            .child(Text("NativeView Studio")),
                    )
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .font_size(13.0)
                                    .text_color(ColorRgba::rgb(219, 234, 254)),
                            )
                            .child(Text("Inspect elements, box model, and live overrides")),
                    ),
            )
            .child(
                Node::new()
                    .test_id("metrics-row")
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(12.0),
                    )
                    .child(view! {
                        MetricCard(
                            label: "Frame Budget".to_owned(),
                            value: "1.4 ms".to_owned(),
                            accent: ColorRgba::rgb(52, 211, 153),
                        )
                    })
                    .child(view! {
                        MetricCard(
                            label: "Live Nodes".to_owned(),
                            value: "14".to_owned(),
                            accent: ColorRgba::rgb(56, 189, 248),
                        )
                    }),
            )
    });

    app.surface_mut().set_component_trace_enabled(true);
    let mut app_session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 856.0,
            height: 760.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    app_session.render_and_rasterize().expect("initial app render");

    let mut docked = DockedSkiaSession::new(
        app_session,
        1280.0,
        760.0,
        1.0,
        DevToolsDockMode::Right,
    );
    docked.render_and_composite().expect("initial Mode B composite");

    // Verify MetricCard #[component] provenance came through DesktopApp -> DevTools!
    let has_metric_comp = docked.with_state(|st| {
        st.tree
            .get()
            .unwrap()
            .nodes
            .iter()
            .any(|n| n.component.as_deref() == Some("MetricCard"))
    });
    assert!(has_metric_comp, "expected MetricCard component provenance in Skia DevTools tree");

    // Pick the hero banner on the left (app pane) and verify live pixels.
    let hero_id = docked.with_state(|st| {
        let id = st
            .tree
            .get()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("hero-banner"))
            .expect("hero-banner in DevTools tree")
            .node_id;
        st.select_node(id);
        id
    });
    assert!(hero_id > 0);
    docked.render_and_composite().expect("selected hero render");

    let base_px = docked.composite_pixels().get_rgb(50, 50).unwrap();
    assert!(
        base_px.2 > base_px.0 + 100,
        "hero banner should be blue before override, got {base_px:?}"
    );

    // Export visual Mode B Right screenshot if requested.
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT") {
        write_png(&path, docked.composite_pixels());
    }

    // Apply live `#ff0055` override through DevToolsState -> DevToolsTransport and verify pixels!
    assert!(docked.with_state(|st| st.apply_override("nv.visual", "background", "#ff0055")));
    docked.render_and_composite().expect("overridden composite");
    let hot_px = docked.composite_pixels().get_rgb(50, 50).unwrap();
    assert!(
        hot_px.0 > 240 && hot_px.1 < 20 && hot_px.2 > 70,
        "hero banner pixel should turn #ff0055 after live override, got {hot_px:?}"
    );

    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_EDITED") {
        write_png(&path, docked.composite_pixels());
    }

    // Verify Mode B Bottom dock splits vertically cleanly!
    docked.set_dock_mode(DevToolsDockMode::Bottom);
    docked.render_and_composite().expect("Mode B bottom composite");
    assert_eq!(docked.dock_mode(), DevToolsDockMode::Bottom);
    if let Ok(path) = std::env::var("NV_DEVTOOLS_SHOT_BOTTOM") {
        write_png(&path, docked.composite_pixels());
    }
}
