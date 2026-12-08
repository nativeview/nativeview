//! Criterion benchmarks for `nativeview-web-auth-web` non-wasm dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_web_auth::WebAuthBackend;
    use nativeview_web_auth_web::web_web_auth;

    fn bench_web_auth_web(c: &mut Criterion) {
        let host = web_web_auth();
        c.bench_function("web_auth_web_can_authenticate", |b| {
            b.iter(|| black_box(host.can_authenticate().expect("can_auth")));
        });
    }

    criterion_group!(benches, bench_web_auth_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
