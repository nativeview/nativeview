//! Criterion micro-benchmarks of generated `import-rn` components: props encode and frame-0 mount.

fn main() {
    use std::hint::black_box;

    use nativeview_import_rn_tests::switch;
    use nativeview_view::ReactiveSurface;

    let mut c = criterion::Criterion::default().configure_from_args();
    let props = switch::SwitchProps::new().with_value(true).with_disabled(false);
    c.bench_function("import_rn_switch_encode_props", |b| b.iter(|| black_box(&props).encode_props()));
    c.bench_function("import_rn_switch_render_to_store", |b| {
        b.iter(|| ReactiveSurface::render_to_store(|| switch::Switch::builder().value(true).build()))
    });
    c.final_summary();
}
