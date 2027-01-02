use nativeview_abi::NvModStatus;
use nativeview_location::{EARTH_RADIUS_M, GeoBounds, bearing_deg, haversine_distance_m};
use nativeview_map::*;
#[test]
fn web_mercator_projection_rotation_bounds_and_map_props_roundtrip() {
    let viewport = MapViewport::new(800.0, 600.0).expect("viewport");
    let camera = MapCamera {
        center_lat: 37.7749,
        center_lon: -122.4194,
        zoom: 12.5,
        bearing_deg: 35.0,
        pitch_deg: 20.0,
    };
    let center_px =
        lat_lon_to_screen(camera, viewport, camera.center_lat, camera.center_lon).expect("center");
    assert!((center_px.x - 400.0).abs() < 1e-6);
    assert!((center_px.y - 300.0).abs() < 1e-6);

    let test_lat = 37.8044;
    let test_lon = -122.2712;
    let screen = lat_lon_to_screen(camera, viewport, test_lat, test_lon).expect("screen");
    let (lat_back, lon_back) = screen_to_lat_lon(camera, viewport, screen).expect("unproject");
    assert!((lat_back - test_lat).abs() < 1e-5);
    assert!((lon_back - test_lon).abs() < 1e-5);

    let bounds = GeoBounds::from_points(&[(37.70, -122.52), (37.83, -122.35)]).expect("bounds");
    let fitted = fit_bounds_camera(bounds, viewport, 32.0).expect("fit camera");
    assert!(fitted.zoom > 8.0 && fitted.zoom < 16.0);

    let marker = MapMarker::new("ferry", 37.7955, -122.3937).expect("marker");
    let spec = MapViewSpec {
        camera,
        style: MapStyle::Standard,
        shows_user_location: true,
        markers: vec![marker.clone()],
        ..Default::default()
    };
    spec.validate().expect("valid map spec");
    let encoded = spec.encode_props().expect("encode props");
    assert!(!encoded.is_empty());

    let marker_px =
        lat_lon_to_screen(camera, viewport, marker.latitude, marker.longitude).expect("marker px");
    let hit = spec.hit_test_marker(viewport, marker_px, 16.0);
    assert_eq!(hit.map(|m| m.id.as_str()), Some("ferry"));

    // Distance & bearing sanity check (SF to Oakland ~13 km east-northeast)
    let dist = haversine_distance_m(37.7749, -122.4194, 37.8044, -122.2712);
    assert!(dist > 12_500.0 && dist < 14_000.0);
    let brg = bearing_deg(37.7749, -122.4194, 37.8044, -122.2712);
    assert!(brg > 65.0 && brg < 85.0);
}

#[test]
fn poles_antimeridian_bounds_and_non_finite_projection_edge_cases() {
    // Poles clamp cleanly to Web Mercator limits without NaN/Inf.
    let north = project_lat_lon(90.0, 0.0, 4.0).expect("north pole");
    let south = project_lat_lon(-90.0, 0.0, 4.0).expect("south pole");
    assert!(north.x.is_finite() && north.y.is_finite());
    assert!(south.x.is_finite() && south.y.is_finite());
    let (n_lat, _) = unproject_world(north, 4.0).expect("unproject north");
    let (s_lat, _) = unproject_world(south, 4.0).expect("unproject south");
    assert!((n_lat - MAX_MERCATOR_LAT).abs() < 1e-6);
    assert!((s_lat + MAX_MERCATOR_LAT).abs() < 1e-6);
    let pole_to_pole = haversine_distance_m(90.0, 0.0, -90.0, 0.0);
    assert!((pole_to_pole - std::f64::consts::PI * EARTH_RADIUS_M).abs() < 1.0);

    // Antimeridian shortest-arc bounds: 179°E and 179°W span 2°, NOT 358°!
    let cross = GeoBounds::from_points(&[(10.0, 179.0), (12.0, -179.0)]).expect("antimeridian");
    assert_eq!(cross.west, 179.0);
    assert_eq!(cross.east, -179.0);
    assert!((cross.lon_span_deg() - 2.0).abs() < 1e-9);
    let (c_lat, c_lon) = cross.center();
    assert!((c_lat - 11.0).abs() < 1e-9);
    assert!((c_lon.abs() - 180.0).abs() < 1e-9);
    assert!(cross.contains(11.0, 179.5));
    assert!(cross.contains(11.0, -179.5));
    assert!(!cross.contains(11.0, 0.0));

    let vp = MapViewport::new(800.0, 600.0).expect("vp");
    let fit = fit_bounds_camera(cross, vp, 20.0).expect("fit antimeridian");
    assert!(
        fit.zoom > 6.0,
        "antimeridian zoom should frame 2° span, got {}",
        fit.zoom
    );
    assert!((fit.center_lon.abs() - 180.0).abs() < 1e-9);

    // Reject NaN/Inf and out-of-range coordinates in projection & bounds APIs.
    assert_eq!(
        project_lat_lon(f64::NAN, 0.0, 4.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        project_lat_lon(0.0, f64::INFINITY, 4.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        project_lat_lon(0.0, 0.0, f64::NAN),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        project_lat_lon(95.0, 0.0, 4.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        unproject_world(
            WorldPoint {
                x: f64::NAN,
                y: 0.0
            },
            4.0
        ),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        GeoBounds::new(f64::NAN, 0.0, 1.0, 1.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        MapCamera {
            zoom: f64::INFINITY,
            ..Default::default()
        }
        .validate(),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn polar_fit_keeps_both_edges_inside_padding() {
    let vp = MapViewport::new(700., 500.).unwrap();
    let bounds = GeoBounds::new(0., -1., 85., 1.).unwrap();
    let camera = fit_bounds_camera(bounds, vp, 20.).unwrap();
    for lat in [0., 85.] {
        let p = lat_lon_to_screen(camera, vp, lat, 0.).unwrap();
        assert!((19.999..=480.001).contains(&p.y), "{p:?}");
    }
    assert!(fit_bounds_camera(bounds, vp, 250.).is_err());
}
#[test]
fn pitch_changes_screen_position() {
    let vp = MapViewport::new(700., 500.).unwrap();
    let cam = MapCamera::default();
    let flat = lat_lon_to_screen(cam, vp, 10., 0.).unwrap();
    let tilt = lat_lon_to_screen(
        MapCamera {
            pitch_deg: 60.,
            ..cam
        },
        vp,
        10.,
        0.,
    )
    .unwrap();
    assert!(tilt.y > flat.y);
}
