//! Criterion benchmark for `nativeview-splash-skia` Direct-FFI dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_splash::{DirectSplashClient, SplashBackend as _};
    use nativeview_splash_skia::{skia_splash, skia_splash_host_ops};

    fn bench_skia_splash(c: &mut Criterion) {
        let owned = skia_splash_host_ops(skia_splash());
        let direct =
            DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");
        c.bench_function("skia_splash_state_direct", |b| {
            b.iter(|| black_box(direct.state().expect("state")));
        });
    }

    criterion_group!(benches, bench_skia_splash);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
