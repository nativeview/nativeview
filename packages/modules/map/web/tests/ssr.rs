use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_map::MapCamera;
use nativeview_map_web::{Map, Marker};
use nativeview_view::view;

#[test]
fn mount_without_registration_preserves_children_and_a_server_link() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        view! {
           Map(camera: MapCamera{center_lat:48.858,center_lon:2.294,zoom:15.,..Default::default()}) {
               Marker(latitude:48.858,longitude:2.294) {Text("Paris")}
           }
        }
    });
    let mut web = WebBackend::new();
    app.surface_mut().commit_to(FrameId(1), &mut web).unwrap();
    let html = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    for part in [
        "<nv-map ",
        "<nv-map-marker ",
        "Paris",
        "https://www.openstreetmap.org/#map=15/48.858/2.294",
    ] {
        assert!(html.contains(part), "missing {part} in {html}");
    }
    assert!(!html.contains("data-nv-unregistered"));
}
