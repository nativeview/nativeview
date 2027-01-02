use nativeview_map::*;
#[test]
fn clusters_cross_the_date_line_without_losing_points() {
    let points: Vec<_> = (0..100_000)
        .map(|i| (0., if i % 2 == 0 { 179.999 } else { -179.999 }))
        .collect();
    let clusters = cluster_points(&points, 5., 40.).unwrap();
    assert_eq!(clusters.len(), 1);
    assert_eq!(clusters[0].count, 100_000);
    assert!((clusters[0].longitude.abs() - 180.).abs() < 1e-8);
    assert!(cluster_points(&[], 0., 40.).unwrap().is_empty());
    assert!(cluster_points(&[(91., 0.)], 0., 40.).is_err());
    assert!(cluster_points(&points, 5., 0.).is_err());
}
#[test]
fn fit_above_a_sheet() {
    let cam = fit_bounds(
        GeoBounds::new(0., -1., 0., 1.).unwrap(),
        MapViewport::new(600., 600.).unwrap(),
        MapPadding {
            bottom: 200.,
            ..Default::default()
        },
    )
    .unwrap();
    let p = lat_lon_to_screen(cam, MapViewport::new(600., 600.).unwrap(), 0., 0.).unwrap();
    assert!((p.y - 200.).abs() < 1e-7);
}
