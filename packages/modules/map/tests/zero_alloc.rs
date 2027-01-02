use nativeview_map::{MapCamera, MapViewport, lat_lon_to_screen, screen_to_lat_lon};
use nativeview_test_support::count_allocs;
use std::hint::black_box;

nativeview_test_support::install_counting_allocator!();

#[test]
fn projecting_a_moving_marker_does_not_allocate() {
    let camera = MapCamera {
        center_lon: 179.9,
        bearing_deg: 18.,
        pitch_deg: 45.,
        ..Default::default()
    };
    let viewport = MapViewport::new(390., 844.).unwrap();
    let (_, allocations) = count_allocs(|| {
        for tick in 0..1000 {
            let longitude = -179.99 + f64::from(tick) * 0.0001;
            let position = lat_lon_to_screen(camera, viewport, 0., black_box(longitude)).unwrap();
            let (_, recovered) = screen_to_lat_lon(camera, viewport, position).unwrap();
            assert!((longitude - recovered).abs() < 1e-8);
        }
    });
    assert_eq!(allocations, 0);
}
