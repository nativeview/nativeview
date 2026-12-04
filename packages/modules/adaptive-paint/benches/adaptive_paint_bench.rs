//! Criterion micro-benchmarks for `nativeview-adaptive-paint`: sparse 4-word `AdaptivePaint` row
//! reads/writes and system-color fallback lookups.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_adaptive_paint::{default_system_fallbacks, AdaptivePaint, SemanticTone, SystemColor};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_adaptive_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            tx.edit::<AdaptivePaint>(n)
                .bg_system(if i % 2 == 0 {
                    SystemColor::SurfaceBase
                } else {
                    SystemColor::SurfaceElevated
                })
                .fg_system(SystemColor::LabelPrimary)
                .bg_tone(SemanticTone::Default)
                .dark_bg(Some(Rgba::rgb(18, 22, 30)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("adaptive_paint_read_64_rows", |b| {
            b.iter(|| {
                let mut acc = 0u32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<AdaptivePaint>(black_box(n)) {
                        let (l, d) = default_system_fallbacks(row.bg_system());
                        acc = acc.wrapping_add(l.to_u32()).wrapping_add(d.to_u32());
                        if let Some(dbg) = row.dark_bg() {
                            acc = acc.wrapping_add(u32::from(dbg.r()));
                        }
                    }
                }
                black_box(acc)
            });
        });
    }

    criterion_group!(benches, bench_adaptive_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
