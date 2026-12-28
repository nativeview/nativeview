#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_print_web::WebPrint::default());
    let ops = nativeview_print_web::web_print_host_ops(backend);
    let client = nativeview_print::DirectPrintClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("print_web/capabilities", |b| {
        b.iter(|| black_box(&client).capabilities().expect("capabilities"))
    });
    group.final_summary();
}
