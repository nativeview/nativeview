//! Browser handshake validation on ordinary and unsupported requests.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use criterion::Criterion;
    use nativeview_websocket::Options;
    use std::hint::black_box;
    let mut criterion = Criterion::default().configure_from_args();
    for origin in [None, Some("https://example.test".to_owned())] {
        let mut options = Options::new("wss://example.test/chat");
        options.origin = origin;
        let name = if options.origin.is_some() {
            "browser/reject_origin"
        } else {
            "browser/validate"
        };
        criterion.bench_function(name, |b| {
            b.iter(|| nativeview_websocket_web::validate(black_box(&options)))
        });
    }
    criterion.final_summary();
}
#[cfg(target_arch = "wasm32")]
fn main() {}
