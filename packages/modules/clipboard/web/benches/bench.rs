//! Criterion micro-benchmark for `nativeview-clipboard-web` Direct-FFI shadow buffer dispatch.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_clipboard::spec::ClipboardBackend as GeneratedClipboardBackend;
    use nativeview_clipboard::{box_clipboard_host_ops, DirectClipboardClient};
    use nativeview_clipboard_web::WebClipboard;

    fn bench_web_clipboard(c: &mut Criterion) {
        let clip = Arc::new(WebClipboard::headless());
        clip.set_shadow_text(Some("benchmark-payload".into()));
        let ops = box_clipboard_host_ops(clip);
        let direct = DirectClipboardClient::from_owned_ops(&ops, SurfaceToken::NULL)
            .expect("valid clipboard host ops");
        c.bench_function("clipboard_web_has_text_direct", |b| {
            b.iter(|| black_box(direct.has_text().expect("has_text succeeds")));
        });
    }

    criterion_group!(benches, bench_web_clipboard);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
