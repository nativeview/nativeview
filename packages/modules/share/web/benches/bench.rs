#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_share::ShareBackend;
    use nativeview_share_web::web_share;

    fn bench_share_web(c: &mut Criterion) {
        let backend = web_share();
        c.bench_function("share_web_can_share", |b| {
            b.iter(|| black_box(backend.can_share().expect("can_share")));
        });
    }

    criterion_group!(benches, bench_share_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
