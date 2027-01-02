#[cfg(target_arch = "wasm32")]
fn main() {}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_map::{MapCamera, MapViewport, cluster_points, lat_lon_to_screen};
    use std::hint::black_box;
    let mut c = criterion::Criterion::default().configure_from_args();
    let viewport = MapViewport::new(390., 844.).unwrap();
    let camera = MapCamera {
        pitch_deg: 45.,
        bearing_deg: 30.,
        ..Default::default()
    };
    c.bench_function("project tilted marker", |b| {
        b.iter(|| lat_lon_to_screen(black_box(camera), viewport, 10., 22.))
    });
    let points: Vec<_> = (0..100_000)
        .map(|i| {
            (
                f64::from(i % 1000) * 0.1 - 50.,
                f64::from(i / 1000) * 3. - 150.,
            )
        })
        .collect();
    c.bench_function("cluster 100k", |b| {
        b.iter(|| cluster_points(black_box(&points), 5., 40.))
    });
    c.final_summary();
}
