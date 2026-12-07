//! Headless verification of `packages/modules/native-component/example`:
//! - Generated `import-rn` `rating_card::RatingCard` mounts `nv.native_component` with typed
//!   `NvBinValue` props, re-encodes on reactive button presses, mounts slotted children, and
//!   routes `onRate` / `onReset` custom events into Rust state.
//! - `NativeComponentWebSystem` SSR emits `<nv-rating-card data-nv-component="RatingCard">` for
//!   the registered component and `data-nv-unregistered` + `placeholder_label` for the fallback.
//! - `nativeview_codegen::import_rn_file` matches the spec on disk (CLI parity).
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use nativeview_abi::{BinValueView, EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_example_native_component::app::NativeComponentShowcaseApp;
use nativeview_example_native_component::rating_card::{self, RatingCardRateEvent};
use nativeview_example_native_component::{RATING_CARD_ELEMENT_TAG, UNREGISTERED_COMPONENT_NAME};
use nativeview_native_component::{placeholder_label, NativeComponent, NativeComponentProps};
use nativeview_native_component_web::NativeComponentWebSystem;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

fn node_text(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let store = app.surface().store();
    let id = store
        .get_by_test_id(test_id)
        .expect("node with test_id must exist");
    store
        .try_row::<TextContent>(id)
        .map(|row| row.text().to_owned())
        .unwrap_or_default()
}

fn custom_event(node: nativeview_store::NodeId, name: &str, data: &[u8]) -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    batch.push_custom_with_flags(
        SurfaceId::ROOT,
        node,
        TimestampUs(1),
        name,
        data,
        EventFlags::NO_BUBBLE,
    );
    batch
}

#[test]
fn headless_props_reencode_children_and_typed_events() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, NativeComponentShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    app.surface_mut()
        .commit_to(FrameId(1), &mut headless)
        .expect("commit frame 1");

    let card_node = app
        .surface()
        .store()
        .get_by_test_id("rating-card-node")
        .expect("rating-card-node");
    let unreg_node = app
        .surface()
        .store()
        .get_by_test_id("unregistered-component-node")
        .expect("unregistered-component-node");

    // Initial nv.native_component row + NvBinValue props + slotted NV child.
    {
        let store = app.surface().store();
        let row = store
            .try_row::<NativeComponent>(card_node)
            .expect("RatingCard row");
        assert_eq!(row.component(), rating_card::COMPONENT_NAME);
        let props = store
            .resource::<NativeComponentProps>(row.props())
            .expect("RatingCard props");
        let map = BinValueView::parse(props).expect("valid NvBinValue map");
        assert_eq!(map.map_get("title").and_then(|v| v.as_str()), Some("Release Readiness"));
        assert_eq!(map.map_get("rating").and_then(|v| v.as_i64()), Some(3));
        assert_eq!(map.map_get("maxRating").and_then(|v| v.as_i64()), Some(5));
        assert_eq!(map.map_get("interactive").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(map.map_get("variant").and_then(|v| v.as_str()), Some("detailed"));
        assert_eq!(map.map_get("highlightOpacity").and_then(|v| v.as_f64()), Some(1.0));
        assert_eq!(store.children(card_node).len(), 1, "ViewProps component mounts slotted child");

        let unreg_row = store
            .try_row::<NativeComponent>(unreg_node)
            .expect("unregistered row");
        assert_eq!(unreg_row.component(), UNREGISTERED_COMPONENT_NAME);
    }

    // Mutate props via UI buttons -> row re-encodes updated NvBinValue map.
    press_test_id(app.surface_mut(), "btn-rating-inc").expect("rating inc");
    press_test_id(app.surface_mut(), "btn-toggle-interactive").expect("toggle interactive");
    press_test_id(app.surface_mut(), "btn-toggle-variant").expect("toggle variant");
    press_test_id(app.surface_mut(), "btn-cycle-title").expect("cycle title");
    press_test_id(app.surface_mut(), "accent-sky").expect("select sky");
    app.surface_mut()
        .commit_to(FrameId(2), &mut headless)
        .expect("commit frame 2");

    {
        let store = app.surface().store();
        let row = store
            .try_row::<NativeComponent>(card_node)
            .expect("RatingCard row");
        let props = store
            .resource::<NativeComponentProps>(row.props())
            .expect("RatingCard props");
        let map = BinValueView::parse(props).expect("valid NvBinValue map");
        assert_eq!(map.map_get("title").and_then(|v| v.as_str()), Some("Audio Engine Latency"));
        assert_eq!(map.map_get("rating").and_then(|v| v.as_i64()), Some(4));
        assert_eq!(map.map_get("interactive").and_then(|v| v.as_bool()), Some(false));
        assert_eq!(map.map_get("variant").and_then(|v| v.as_str()), Some("compact"));
        assert_eq!(map.map_get("highlightOpacity").and_then(|v| v.as_f64()), Some(0.55));
    }

    // Host emits `onRate` (valid + malformed dropped) and `onReset`.
    let payload = RatingCardRateEvent {
        rating: 5,
        previous_rating: 4,
        source: "headless".to_owned(),
    }
    .to_bin_bytes()
    .expect("encode onRate");
    assert!(app
        .surface_mut()
        .dispatch_events(custom_event(card_node, "onRate", &payload).as_validated()));
    let _ = app
        .surface_mut()
        .dispatch_events(custom_event(card_node, "onRate", &[0xFF, 0x00]).as_validated());
    app.surface_mut()
        .commit_to(FrameId(3), &mut headless)
        .expect("commit frame 3");
    assert_eq!(
        node_text(&app, "events-readout"),
        "Host Events: onRate=1 | onReset=0 | Last: onRate(rating=5, prev=4, source=headless)"
    );
    assert!(node_text(&app, "props-readout").contains("rating=5/5"));

    assert!(app
        .surface_mut()
        .dispatch_events(custom_event(card_node, "onReset", &[]).as_validated()));
    app.surface_mut()
        .commit_to(FrameId(4), &mut headless)
        .expect("commit frame 4");
    assert_eq!(
        node_text(&app, "events-readout"),
        "Host Events: onRate=1 | onReset=1 | Last: onReset()"
    );
    assert!(node_text(&app, "props-readout").contains("rating=0/5"));
}

#[test]
fn web_ssr_emits_custom_element_and_unregistered_placeholder() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, NativeComponentShowcaseApp::new);
    let mut web = WebBackend::new();
    nativeview_native_component_web::register(
        web.table_registry_mut(),
        NativeComponentWebSystem::new()
            .with_element(rating_card::COMPONENT_NAME, RATING_CARD_ELEMENT_TAG),
    );
    app.surface_mut()
        .commit_to(FrameId(1), &mut web)
        .expect("web commit");

    let html = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(
        html.contains(&format!("<{RATING_CARD_ELEMENT_TAG}")),
        "expected registered Custom Element tag in SSR: {html}"
    );
    assert!(
        html.contains("data-nv-component=\"RatingCard\""),
        "expected data-nv-component=\"RatingCard\" in SSR: {html}"
    );
    assert!(
        html.contains(&format!("data-nv-component=\"{UNREGISTERED_COMPONENT_NAME}\"")),
        "expected unregistered component attr in SSR: {html}"
    );
    assert!(
        html.contains("data-nv-unregistered=\"\""),
        "expected data-nv-unregistered marker in SSR: {html}"
    );
    assert!(
        html.contains(&placeholder_label(UNREGISTERED_COMPONENT_NAME)),
        "expected canonical placeholder label in SSR: {html}"
    );
}

#[test]
fn cli_import_rn_generator_accepts_example_spec() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("specs")
        .join("RatingCardNativeComponent.ts");
    let output = nativeview_codegen::import_rn_file(&spec)
        .expect("nv codegen import-rn must parse specs/RatingCardNativeComponent.ts");
    let rust = &output.rust_module.content;
    assert!(rust.contains("pub const COMPONENT_NAME: &str = \"RatingCard\";"));
    assert!(rust.contains("pub fn RatingCard("));
    assert!(rust.contains("pub struct RatingCardRateEvent"));
    assert!(rust.contains(".on_payload(\"onRate\", on_rate, RatingCardRateEvent::decode_bin)"));
    assert!(rust.contains(".on_unit(\"onReset\", on_reset)"));
}
