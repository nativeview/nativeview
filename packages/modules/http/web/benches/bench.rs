//! Criterion micro-benchmark for `nativeview-http-browser` request validation.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_http::{HttpHeader, HttpRequest};
    use nativeview_http_browser::validate_browser_request;

    fn bench_browser_validation(c: &mut Criterion) {
        let mut req = HttpRequest::get("https://nativeview.org/docs/modules/http?tab=api");
        req.headers.push(HttpHeader {
            name: "Accept".into(),
            value: "application/json".into(),
        });
        c.bench_function("http_browser_validate_request", |b| {
            b.iter(|| {
                let norm = validate_browser_request(black_box(&req)).expect("valid request");
                black_box(norm.url.len())
            });
        });
    }

    criterion_group!(benches, bench_browser_validation);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
