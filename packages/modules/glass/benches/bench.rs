use criterion::{black_box, criterion_group, criterion_main, Criterion};
use nativeview_glass::{sdf, Glass, GlassSpec};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn bench_glass(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    GlassSpec::regular().interactive(true).apply_to(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());

    c.bench_function("glass_row_read_and_optics", |b| {
        b.iter(|| {
            let row = store.try_row::<Glass>(black_box(n)).unwrap();
            black_box(row.variant().resolve_optics(
                row.refraction(),
                row.specular(),
                row.glass_flags()
                    .contains(nativeview_glass::GLASS_FLAG_INTERACTIVE),
            ))
        });
    });

    c.bench_function("glass_sdf_smooth_union_and_lens", |b| {
        b.iter(|| {
            let a = sdf::sd_superellipse_box(black_box(18.0), black_box(6.0), 40.0, 20.0, 16.0, 3.6);
            let d = sdf::smin_poly(a, black_box(4.0), 24.0);
            let uv = sdf::lens_displacement_at(black_box(4.0), black_box(20.0), 80.0, 40.0, 16.0, true, 0.75);
            black_box((d, uv))
        });
    });
}

criterion_group!(benches, bench_glass);
criterion_main!(benches);
