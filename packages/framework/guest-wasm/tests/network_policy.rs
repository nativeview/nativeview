//! Application WebSockets never inherit host authority or a granted HTTP origin.
use nativeview_abi::NvModStatus;
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_guest_wasm::policy::{
    OriginPolicyConfig, OriginPolicyProxy, PermissionStore, ProxyAction, SVC_HTTP, SVC_WEBSOCKET,
};
use nativeview_http::{HttpCachePolicy, HttpHeader, HttpRequest, NV_MOD_HTTP_METHOD_SEND};
use nativeview_websocket::spec::NV_MOD_WEB_SOCKET_METHOD_CONNECT;
use std::sync::Arc;

#[test]
fn origin_grants_exclude_proxy_control_and_raw_sockets() {
    let dir = tempfile::tempdir().unwrap();
    let policy = OriginPolicyProxy::new(
        OriginPolicyConfig::new("https://example.test"),
        Arc::new(PermissionStore::with_data_root(dir.path())),
    );
    assert!(matches!(
        policy.evaluate_call(SVC_WEBSOCKET, NV_MOD_WEB_SOCKET_METHOD_CONNECT, &[]),
        ProxyAction::Deny(NvModStatus::PermissionDenied)
    ));
    let mut request = HttpRequest::get("https://example.test/data");
    request.cache_policy_override = Some(HttpCachePolicy::UseProtocol);
    let bytes = request.encode_to_vec().unwrap();
    let ProxyAction::Forward { req, .. } =
        policy.evaluate_call(SVC_HTTP, NV_MOD_HTTP_METHOD_SEND, &bytes)
    else {
        panic!("same-origin HTTP denied")
    };
    assert_eq!(
        HttpRequest::decode_exact(&req)
            .unwrap()
            .cache_policy_override,
        Some(HttpCachePolicy::NoStore)
    );
    for name in [
        "Host",
        "pRoXy-Authorization",
        "Upgrade",
        "Connection",
        "Proxy-Connection",
    ] {
        request.headers = vec![HttpHeader {
            name: name.into(),
            value: "x".into(),
        }];
        assert!(matches!(
            policy.evaluate_call(
                SVC_HTTP,
                NV_MOD_HTTP_METHOD_SEND,
                &request.encode_to_vec().unwrap()
            ),
            ProxyAction::Deny(NvModStatus::PermissionDenied)
        ));
    }
}
