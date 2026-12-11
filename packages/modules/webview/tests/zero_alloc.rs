//! Global-allocator verification (`CountingAlloc`) proving **0 heap allocations** on every
//! WebView Direct-FFI POD control-plane hot path and URL validation hot path.

use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_webview::{
    box_web_view_host_ops, validate_data_partition, validate_webview_url, DirectWebViewClient,
    MemoryWebView, WebViewBackend, WebViewConfig,
};

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_allocator_positive_control() {
    assert_counts_only_this_thread();
    let (len, allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(allocs > 0, "positive control must observe heap allocation");
}

#[test]
fn direct_webview_pod_controls_and_url_validation_allocate_zero_bytes() {
    let mem = Arc::new(MemoryWebView::new());
    let sid = mem
        .create_session(
            SurfaceToken::NULL,
            WebViewConfig {
                initial_url: "https://example.com/start".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: Some("origin_zero_alloc".into()),
                ephemeral: false,
            },
        )
        .expect("create_session");
    let ops = box_web_view_host_ops(Arc::clone(&mem));
    let client = DirectWebViewClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    let ((), allocs) = count_allocs(|| {
        for _ in 0..64 {
            let caps = client.capabilities().expect("capabilities");
            assert!(caps.supported);
            client
                .set_allows_back_forward(sid, false)
                .expect("set_allows_back_forward");
            client
                .set_allows_back_forward(sid, true)
                .expect("set_allows_back_forward");
            client.stop_loading(sid).expect("stop_loading");
            let nav = client.navigation_state(sid).expect("navigation_state");
            assert_eq!(nav.progress_bps, 10_000);
            assert_eq!(
                validate_webview_url("  https://example.com/path"),
                Some("https://example.com/path")
            );
            assert_eq!(validate_webview_url("javascript:alert(1)"), None);
            assert_eq!(validate_data_partition("origin_a-1.0"), Some("origin_a-1.0"));
            assert_eq!(validate_data_partition("../escape"), None);
        }
    });
    assert_eq!(
        allocs, 0,
        "DirectWebViewClient POD calls and validate_webview_url must allocate 0 bytes"
    );
}
