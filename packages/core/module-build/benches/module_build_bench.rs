#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_module_build::split_pkg_config_flags;

    let mut c = criterion::Criterion::default().configure_from_args();
    let sample = "-I/usr/include/glib-2.0 -I/usr/lib/x86_64-linux-gnu/glib-2.0/include -pthread -lgio-2.0 -lgobject-2.0 -lglib-2.0";
    c.bench_function("split_pkg_config_flags", |b| {
        b.iter(|| black_box(split_pkg_config_flags(black_box(sample))))
    });
    c.final_summary();
}
