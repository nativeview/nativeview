//! Criterion micro-benchmarks for `nativeview-paint-effects`: `BackgroundPattern` sparse-table
//! row reads (what every renderer does per painted node) and per-frame pattern updates.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_paint_effects::{BackgroundPattern, PatternKind};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    const KINDS: [PatternKind; 4] =
        [PatternKind::Dots, PatternKind::Grid, PatternKind::Stripes, PatternKind::Rings];

    fn bench_background_pattern_table(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64usize {
            let n = tx.create();
            tx.edit::<BackgroundPattern>(n)
                .kind(KINDS[i % KINDS.len()])
                .color(Rgba::new(56, 189, 248, 51))
                .spacing(24.0)
                .stroke(1.0)
                .angle_deg(45.0)
                .mask_angle_deg(180.0)
                .mask_end(0.75);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("background_pattern_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0.0f32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<BackgroundPattern>(black_box(n))
                        && row.kind() != PatternKind::None
                    {
                        sum += row.spacing() * row.stroke() + row.mask_end() - row.mask_start();
                    }
                }
                black_box(sum)
            });
        });

        c.bench_function("background_pattern_animate_64_rows", |b| {
            let mut step = 0usize;
            b.iter(|| {
                step = step.wrapping_add(1);
                let mut tx = store.tx();
                for (i, &n) in nodes.iter().enumerate() {
                    tx.edit::<BackgroundPattern>(n)
                        .spacing(16.0 + ((i + step) & 7) as f32)
                        .angle_deg(((i + step) % 360) as f32);
                }
                tx.commit_into(&mut changes);
                black_box(changes.touched.len())
            });
        });
    }

    criterion_group!(benches, bench_background_pattern_table);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
