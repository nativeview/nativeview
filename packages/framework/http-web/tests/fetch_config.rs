//! Native contract tests for `FetchConfig`, URL formatting, bearer token validation,
//! `CredentialsMode`, and `BrowserClock` monotonicity.

use nativeview_http_web::{
    BrowserClock, CredentialsMode, FetchCacheMode, FetchConfig, FetchTransport,
};
use nativeview_query::Clock;
use nativeview_rpc::{
    call, encode_get_query_param, procedures, Effect, RpcError, TransportErrorKind,
    DEFAULT_MAX_GET_QUERY_BYTES,
};

procedures! {
    query Ping = "demo.v1.Health/Ping" (u64) -> u64, ();
}

#[test]
fn fetch_config_urls_credentials_and_bearer_validation_work() {
    let same = FetchConfig::same_origin();
    assert_eq!(same.credentials, CredentialsMode::SameOrigin);
    assert_eq!(same.credentials.as_js_str(), "same-origin");
    assert_eq!(same.build_url("issues.v1.Issues/List"), "/rpc/issues.v1.Issues/List");

    let cross = FetchConfig::with_base_url("http://localhost:3000/")
        .with_rpc_prefix("/api/rpc/")
        .with_credentials(CredentialsMode::Include)
        .with_timeout_ms(5_000)
        .with_max_response_bytes(1024);
    assert_eq!(
        cross.build_url("issues.v1.Issues/List"),
        "http://localhost:3000/api/rpc/issues.v1.Issues/List"
    );
    assert_eq!(cross.credentials.as_js_str(), "include");

    let bearer = FetchConfig::same_origin()
        .with_bearer_token("tok_abc_123")
        .unwrap();
    assert_eq!(bearer.auth_header(), Some("Bearer tok_abc_123"));
    assert_eq!(bearer.credentials, CredentialsMode::Omit);

    assert!(FetchConfig::same_origin().with_bearer_token("").is_err());
    assert!(FetchConfig::same_origin()
        .with_bearer_token("bad\r\nheader")
        .is_err());

    let clock = BrowserClock::new();
    let t0 = clock.now_ms();
    let t1 = clock.now_ms();
    assert!(t1 >= t0);
}

#[test]
fn fetch_config_get_query_selection_and_url_formatting() {
    let cfg = FetchConfig::same_origin();
    assert!(cfg.use_get_for_queries);
    assert_eq!(cfg.max_get_query_bytes, DEFAULT_MAX_GET_QUERY_BYTES);
    assert_eq!(cfg.query_cache_mode, FetchCacheMode::NoCache);
    assert_eq!(cfg.query_cache_mode.as_js_str(), "no-cache");

    let cached = FetchConfig::same_origin().with_query_cache_mode(FetchCacheMode::Default);
    assert_eq!(cached.query_cache_mode, FetchCacheMode::Default);
    assert_eq!(cached.query_cache_mode.as_js_str(), "default");
    assert_eq!(FetchCacheMode::NoStore.as_js_str(), "no-store");

    // Small Query -> GET; large Query (> 2048) -> POST; Action -> always POST.
    assert!(cfg.should_use_get(Effect::Query, 0));
    assert!(cfg.should_use_get(Effect::Query, DEFAULT_MAX_GET_QUERY_BYTES));
    assert!(!cfg.should_use_get(Effect::Query, DEFAULT_MAX_GET_QUERY_BYTES + 1));
    assert!(!cfg.should_use_get(Effect::Action, 0));
    assert!(!cfg.should_use_get(Effect::Action, 16));

    // Disabling GET forces POST even for small Query.
    let post_only = FetchConfig::same_origin().with_get_for_queries(false);
    assert!(!post_only.should_use_get(Effect::Query, 4));

    let payload = [0x18u8, 0x2a];
    assert_eq!(
        cfg.build_get_url("demo.v1.Health/Ping", &payload),
        format!(
            "/rpc/demo.v1.Health/Ping?q={}",
            encode_get_query_param(&payload)
        )
    );
}

#[test]
fn native_fetch_transport_returns_config_error_cleanly() {
    let transport = FetchTransport::same_origin();
    let mut fut = std::pin::pin!(call::<Ping>(&transport, &1));
    let waker = core::task::Waker::noop();
    let mut cx = core::task::Context::from_waker(waker);
    let res = match core::future::Future::poll(fut.as_mut(), &mut cx) {
        core::task::Poll::Ready(r) => r,
        core::task::Poll::Pending => panic!("native FetchTransport must return immediately"),
    };
    match res {
        Err(RpcError::Transport(err)) => assert_eq!(err.kind, TransportErrorKind::Config),
        other => panic!("expected TransportErrorKind::Config on native, got {other:?}"),
    }
}
