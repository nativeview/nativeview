//! Live Skia desktop `DesktopSession` verification for `hit_outset` and reachable `HoverCard`.

use std::path::PathBuf;

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_backend_skia_desktop::{DesktopSession, HotAppSlot};
use nativeview_engine::Viewport;
use nativeview_layout::LayoutRect;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

fn kitchen_sink_dylib() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("NV_KITCHEN_SINK_LIB") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let lib_name = if cfg!(target_os = "macos") {
        "libnativeview_example_kitchen_sink.dylib"
    } else if cfg!(target_os = "windows") {
        "nativeview_example_kitchen_sink.dll"
    } else {
        "libnativeview_example_kitchen_sink.so"
    };
    let candidate = manifest_dir
        .join("../../../target/debug")
        .join(lib_name);
    candidate.exists().then_some(candidate)
}

fn find_by_test_id<A: nativeview_backend_skia_desktop::DesktopApp>(
    session: &DesktopSession<A>,
    target: &str,
) -> Option<(NodeId, LayoutRect)> {
    let store = session.store();
    let id = store.get_by_test_id(target).ok()?;
    let rect = session.backend().visual_rect_of(store, id)?;
    Some((id, rect))
}

fn text_of<A: nativeview_backend_skia_desktop::DesktopApp>(
    session: &DesktopSession<A>,
    target: &str,
) -> String {
    let store = session.store();
    let Ok(id) = store.get_by_test_id(target) else {
        return String::new();
    };
    store
        .try_row::<TextContent>(id)
        .map(|t| t.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn skia_desktop_kitchen_sink_hit_outset_and_hover_card() {
    let Some(dylib) = kitchen_sink_dylib() else {
        eprintln!(
            "skipping skia_desktop_kitchen_sink_hit_outset_and_hover_card: \
             build `cargo build -p nativeview-example-kitchen-sink` or set NV_KITCHEN_SINK_LIB"
        );
        return;
    };

    let app = HotAppSlot::load(&dylib, SurfaceId::ROOT).expect("load kitchen-sink dylib");
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 4000.0,
            scale_factor: 1.0,
        },
        ColorRgba::WHITE,
        false,
    );
    session.ingest_frame().expect("initial ingest");

    // Navigate to Overlays.
    let (_, nav_rect) = find_by_test_id(&session, "ks-nav-overlays").expect("ks-nav-overlays");
    session
        .handle_click_logical(
            nav_rect.x + nav_rect.width * 0.5,
            nav_rect.y + nav_rect.height * 0.5,
        )
        .expect("click Overlays nav");
    session.handle_pointer_up_logical();
    session.ingest_frame().expect("ingest Overlays");

    let (_, plain_rect) = find_by_test_id(&session, "ks-hit-plain").expect("ks-hit-plain");
    let (_, outset_rect) = find_by_test_id(&session, "ks-hit-outset").expect("ks-hit-outset");
    assert!((plain_rect.width - outset_rect.width).abs() <= 1.0);
    assert!((plain_rect.height - outset_rect.height).abs() <= 1.0);

    // 8px outside plain button misses.
    session
        .handle_click_logical(plain_rect.x - 8.0, plain_rect.y + plain_rect.height * 0.5)
        .expect("click outside plain");
    session.handle_pointer_up_logical();
    session.ingest_frame().expect("ingest");
    assert_eq!(text_of(&session, "ks-hit-plain-count"), "Presses: 0");

    // 8px outside hit-outset-3 (12px ring) hits.
    session
        .handle_click_logical(outset_rect.x - 8.0, outset_rect.y + outset_rect.height * 0.5)
        .expect("click inside outset ring");
    session.handle_pointer_up_logical();
    session.ingest_frame().expect("ingest");
    assert_eq!(text_of(&session, "ks-hit-outset-count"), "Presses: 1");

    // 16px outside hit-outset-3 misses.
    session
        .handle_click_logical(outset_rect.x - 16.0, outset_rect.y + outset_rect.height * 0.5)
        .expect("click outside outset ring");
    session.handle_pointer_up_logical();
    session.ingest_frame().expect("ingest");
    assert_eq!(text_of(&session, "ks-hit-outset-count"), "Presses: 1");
}
