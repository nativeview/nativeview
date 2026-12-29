use super::*;

#[test]
fn renders_valid_sw_with_skip_waiting_origin_check_and_sanitized_push_url() {
    let js = render_pwa_service_worker_js(&PwaSwOptions {
        cache_prefix: "acme-app".to_owned(),
        cache_version: "2026.1".to_owned(),
        precache_urls: vec![
            "/".to_owned(),
            "/sw.js".to_owned(),
            "/index.html".to_owned(),
            "/a\u{2028}b".to_owned(),
        ],
        immediate_skip_waiting: false,
        push_hooks: true,
        default_push_title: Some("Acme".to_owned()),
        default_push_icon: Some("/nv-app-icon-192.png".to_owned()),
    });
    assert!(js.contains("NV_SKIP_WAITING"));
    assert!(js.contains("isSameOriginSource(event.source)"));
    assert!(js.contains("self.clients.claim()"));
    assert!(js.contains("addEventListener(\"push\""));
    assert!(js.contains("const url = resolveSameOriginUrlOrNull(n.url);"));
    assert!(js.contains("addEventListener(\"notificationclick\""));
    assert!(!js.contains('\u{2028}'), "U+2028 must be escaped in JS");
    assert!(!js.contains('\u{2029}'), "U+2029 must be escaped in JS");
    assert!(!js.contains("\"/sw.js\""), "sw.js itself must never be precached");
    assert!(js.contains("\"/index.html\""));

    if let Ok(tmp) = tempfile::tempdir() {
        let sw_path = tmp.path().join("sw.js");
        std::fs::write(&sw_path, &js).expect("write sw.js");
        if let Ok(out) = std::process::Command::new("node")
            .arg("--check")
            .arg(&sw_path)
            .output()
        {
            assert!(
                out.status.success(),
                "node --check failed for emitted sw.js:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[test]
fn validates_sw_urls_injects_before_last_real_body_and_supports_nonce() {
    assert!(validate_sw_url_or_scope("/sw.js").is_ok());
    assert!(validate_sw_url_or_scope("/app/").is_ok());
    for bad in [
        "",
        "javascript:alert(1)",
        "data:text/javascript,1",
        "../sw.js",
        "/app/%2e%2e/sw.js",
        "//evil.example/sw.js",
        "/sw.js\n",
    ] {
        assert!(validate_sw_url_or_scope(bad).is_err(), "must reject {bad:?}");
    }

    let html = "<!doctype html><html><head><title>A</title></head><body>\
                <!-- </body> --><script>var s='</body>';</script><div id=\"app\"></div></body></html>";
    let once =
        inject_sw_registration_html_with_nonce(html, "/sw.js", "/", Some("abc123")).expect("inject");
    assert!(once.contains("<script data-nv-sw-register nonce=\"abc123\">"));
    assert!(once.contains(".catch(function(){})"));
    let injected_pos = once.find("data-nv-sw-register").expect("tag");
    let app_div_pos = once.find("<div id=\"app\"></div>").expect("app div");
    assert!(
        injected_pos > app_div_pos,
        "must inject before real final </body>, not inside comment/script:\n{once}"
    );
    let twice = inject_sw_registration_html_with_nonce(&once, "/sw.js", "/", Some("abc123"))
        .expect("idempotent");
    assert_eq!(once, twice);
}
