// region: fit
use nativeview_map::{GeoBounds, MapPadding, MapViewport, fit_bounds};

fn main() {
    let places = GeoBounds::from_points(&[(48.85, 2.35), (48.86, 2.29)]).unwrap();
    let viewport = MapViewport::new(390.0, 844.0).unwrap();
    let padding = MapPadding {
        top: 60.0,
        bottom: 300.0,
        left: 24.0,
        right: 24.0,
    };
    let camera = fit_bounds(places, viewport, padding).unwrap();
    assert!(camera.zoom > 0.0);
}
// endregion: fit
