//! Criterion micro-benchmark for `nativeview-system-env-web` Direct-FFI theme query dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_system_env::spec::SystemEnvBackend as GeneratedSystemEnvBackend;
    use nativeview_system_env::{box_system_env_backend_host_ops, DirectSystemEnvClient};
    use nativeview_system_env_web::{theme_from_media_flags, WebSystemEnv};

    fn bench_system_env_web(c: &mut Criterion) {
        let env = Arc::new(WebSystemEnv::new());
        let ops = box_system_env_backend_host_ops(env);
        let direct = DirectSystemEnvClient::from_owned_ops(&ops, SurfaceToken::NULL)
            .expect("valid system-env host ops");
        c.bench_function("system_env_web_get_theme_direct", |b| {
            b.iter(|| black_box(direct.get_theme().expect("get_theme succeeds")));
        });

        c.bench_function("system_env_web_theme_from_flags", |b| {
            b.iter(|| {
                black_box(theme_from_media_flags(
                    black_box(true),
                    black_box(false),
                    black_box(true),
                    black_box(false),
                    black_box(2.0),
                    black_box(1.5),
                ))
            });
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
