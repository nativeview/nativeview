//! Everything the Kitchen Sink shows leads to the place in the source that wrote it.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_example_kitchen_sink_app::{KitchenSinkModule, create_surface_with_store, GallerySection, KitchenSinkState};
use nativeview_test_support::origins::{check_answers_host, check_origins, OriginReport};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[test]
fn every_value_leads_to_its_place() {
    let mut report = OriginReport::default();
    for active_section in GallerySection::ALL {
        let state = KitchenSinkState { active_section, ..Default::default() };
        let mut app = create_surface_with_store(SurfaceId::ROOT, Arc::new(Mutex::new(state)));
        for frame in 1..=3 {
            app.reconcile(FrameId(frame));
        }
        let surface = app.surface();
        report.merge(check_origins(
            surface.store(),
            |id| surface.origin_of(id, true),
            Path::new(ROOT),
        ));
    }
    println!("{report}");
    assert!(report.elements > 1_000 && report.values > 10_000, "the sections mount: {report}");
    assert!(report.problems.is_empty(), "{report}");
}

#[test]
fn the_app_answers_a_host_that_loaded_it() {
    check_answers_host::<KitchenSinkModule>();
}
