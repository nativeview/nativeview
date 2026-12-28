//! Criterion micro-benchmarks for `nativeview-webview`: Direct-FFI POD control plane, URL validation,
//! and SSR-bootstrap `WebView` table reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_webview::{
        box_web_view_host_ops, validate_webview_url, DirectWebViewClient, MemoryWebView, WebView,
        WebViewBackend, WebViewConfig,
    };

    fn bench_webview_direct_ffi_and_policy(c: &mut Criterion) {
        let mem = Arc::new(MemoryWebView::new());
        let sid = mem
            .create_session(
                SurfaceToken::NULL,
                WebViewConfig {
                    initial_url: "https://nv.dev/docs".into(),
                    allows_back_forward: true,
                    javascript_enabled: true,
                    user_agent: None,
                    data_partition: None,
                    ephemeral: false,
                },
            )
            .expect("create_session");
        let ops = box_web_view_host_ops(Arc::clone(&mem));
        let client = DirectWebViewClient::from_owned_ops(&ops, SurfaceToken::NULL)
            .expect("DirectWebViewClient");

        c.bench_function("webview_direct_ffi_pod_controls", |b| {
            b.iter(|| {
                let caps = client.capabilities().expect("capabilities");
                client
                    .set_allows_back_forward(sid, black_box(true))
                    .expect("set_allows_back_forward");
                let nav = client.navigation_state(sid).expect("navigation_state");
                black_box((caps, nav))
            });
        });

        c.bench_function("webview_validate_url_mixed", |b| {
            let samples = [
                "https://nv.dev/docs/getting-started?tab=rust",
                "  HTTP://example.com/path",
                "about:blank",
                "javascript:alert(1)",
                "file:///etc/passwd",
                "//evil.example/x",
            ];
            b.iter(|| {
                let mut ok = 0usize;
                for s in samples {
                    if validate_webview_url(black_box(s)).is_some() {
                        ok += 1;
                    }
                }
                black_box(ok)
            });
        });

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let target = tx.create();
        tx.set_children(NodeId::ROOT, &[target]);
        tx.edit::<WebView>(target)
            .session_id(nativeview_webview::WebViewSessionId(sid))
            .scrollable(true)
            .initial_url("https://nv.dev/docs");
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("webview_table_read_row", |b| {
            b.iter(|| {
                let row = store.try_row::<WebView>(black_box(target)).expect("row");
                black_box((row.session_id(), row.scrollable(), row.initial_url().len()))
            });
        });
    }

    criterion_group!(benches, bench_webview_direct_ffi_and_policy);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
