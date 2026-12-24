//! Everything the workspace shows leads to the place in the source that wrote it.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_studio_workspace_app::{StudioWorkspaceModule, create_surface_with_store, ActiveView, WorkspaceState};
use nativeview_test_support::origins::{check_answers_host, check_origins, OriginReport};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const VIEWS: [ActiveView; 8] = [
    ActiveView::Board,
    ActiveView::ChannelEngineering,
    ActiveView::ChannelDesign,
    ActiveView::Docs,
    ActiveView::Workbench,
    ActiveView::Stream100k,
    ActiveView::Islands,
    ActiveView::Metrics,
];

#[test]
fn every_value_leads_to_its_place() {
    let mut report = OriginReport::default();
    for view in VIEWS {
        for (width, height) in [(1280.0, 800.0), (390.0, 844.0)] {
            let mut state = WorkspaceState::default();
            state.set_viewport_size(width, height);
            state.select_view(view);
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
    }
    println!("{report}");
    assert!(report.elements > 1_000 && report.values > 10_000, "the views mount: {report}");
    assert!(report.problems.is_empty(), "{report}");
}

#[test]
fn the_app_answers_a_host_that_loaded_it() {
    check_answers_host::<StudioWorkspaceModule>();
}
