//! Criterion benchmarks for `nativeview-web-auth`:
//! - URL and callback-scheme validation (`validate_web_auth_request`, `validate_auth_url`, `validate_callback_scheme`)
//! - `can_authenticate` and `cancel_session` across `ServiceSlots` and Direct C-ABI

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_host_services::ServiceSlotsBuilder;
    use nativeview_web_auth::{
        box_web_auth_host_ops, extract_query_param, validate_auth_url, validate_callback_scheme,
        validate_web_auth_request, DirectWebAuthClient, MemoryWebAuth, WebAuthBackend as _,
        WebAuthRequest, WebAuthService,
    };

    fn bench_web_auth(c: &mut Criterion) {
        let req = WebAuthRequest::new(
            "https://accounts.example.com/oauth2/authorize?client_id=nv&redirect_uri=nvauth%3A%2F%2Fcallback&response_type=code&state=xyz",
            "nvauth",
        )
        .with_ephemeral_session(true);

        let mut g_val = c.benchmark_group("web_auth_validate");
        g_val.bench_function("validate_request_zero_alloc", |b| {
            b.iter(|| assert!(black_box(validate_web_auth_request(black_box(&req)).is_ok())));
        });
        g_val.bench_function("validate_auth_url_loopback", |b| {
            b.iter(|| {
                assert!(black_box(
                    validate_auth_url(black_box("http://127.0.0.1:8080/oauth?state=1")).is_ok()
                ))
            });
        });
        g_val.bench_function("validate_callback_scheme", |b| {
            b.iter(|| assert!(black_box(validate_callback_scheme(black_box("nvauth"))).is_ok()));
        });
        g_val.bench_function("extract_query_param", |b| {
            b.iter(|| {
                black_box(extract_query_param(
                    black_box("nvauth://callback?code=abc123&state=xyz"),
                    black_box("code"),
                ))
            });
        });
        g_val.finish();

        let mem = Arc::new(MemoryWebAuth::new());
        let slots = ServiceSlotsBuilder::new()
            .set::<WebAuthService>(Arc::new(WebAuthService::new(Arc::clone(&mem))))
            .build();
        let svc = slots.get::<WebAuthService>().expect("slot");
        let owned = box_web_auth_host_ops(Arc::clone(&mem));
        let direct =
            DirectWebAuthClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("host ops");

        let mut g_ops = c.benchmark_group("web_auth_dispatch");
        g_ops.bench_function("can_authenticate_service_slots", |b| {
            b.iter(|| black_box(svc.can_authenticate().expect("can_auth")));
        });
        g_ops.bench_function("can_authenticate_direct_c_abi", |b| {
            b.iter(|| black_box(direct.can_authenticate().expect("can_auth")));
        });
        g_ops.bench_function("cancel_session_direct_c_abi", |b| {
            b.iter(|| direct.cancel_session().expect("cancel"));
        });
        g_ops.finish();
    }

    criterion_group!(benches, bench_web_auth);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
