//! Criterion micro-benchmark of `nativeview-system-env-web` Direct-FFI theme query dispatch
//! (native: the shared in-memory backend; the browser host's call cost is measured inside wasm by
//! `nativeview-codegen`'s `hybrid_web_host_glue`).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_system_env::spec::SystemEnvBackend as GeneratedSystemEnvBackend;
    use nativeview_system_env::DirectSystemEnvClient;
    use nativeview_system_env_web::{web_system_env_host_ops, WebSystemEnv};

    fn bench_system_env_web(c: &mut Criterion) {
        let ops = web_system_env_host_ops(Arc::new(WebSystemEnv::default()));
        let direct = DirectSystemEnvClient::from_owned_ops(&ops, SurfaceToken::NULL)
            .expect("valid system-env host ops");
        c.bench_function("system_env_web_get_theme_direct", |b| {
            b.iter(|| black_box(direct.get_theme().expect("get_theme succeeds")));
        });
    }

    criterion_group!(benches, bench_system_env_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
