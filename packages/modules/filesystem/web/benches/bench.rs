#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_filesystem::{FilesystemBackend, StandardPathKind};
    use nativeview_filesystem_web::web_filesystem;

    fn bench_filesystem_web(c: &mut Criterion) {
        let backend = web_filesystem();
        c.bench_function("filesystem_web_capabilities", |b| {
            b.iter(|| black_box(backend.capabilities().expect("capabilities")));
        });
        c.bench_function("filesystem_web_standard_path", |b| {
            b.iter(|| black_box(backend.standard_path(StandardPathKind::Data).expect("path")));
        });
    }

    criterion_group!(benches, bench_filesystem_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
