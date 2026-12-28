#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_biometrics_web::WebBiometrics::default());
    let ops = nativeview_biometrics::box_biometrics_host_ops(backend);
    let client = nativeview_biometrics::DirectBiometricsClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("biometrics/browser-fallback", |b| {
        b.iter(|| {
            black_box(&client).probe(
                nativeview_biometrics::Authenticator::Passkey,
                Box::new(|r| {
                    black_box(r).expect("availability");
                }),
            )
        })
    });
    group.final_summary();
}
