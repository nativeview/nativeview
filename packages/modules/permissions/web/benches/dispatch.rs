#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_permissions_web::WebPermissions::default());
    let ops = nativeview_permissions::box_permissions_host_ops(backend);
    let client = nativeview_permissions::DirectPermissionsClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("permissions/browser-fallback", |b| {
        b.iter(|| {
            black_box(&client).check(
                nativeview_permissions::Permission::Camera,
                Box::new(|r| {
                    black_box(r).expect("camera state");
                }),
            )
        })
    });
    group.final_summary();
}
