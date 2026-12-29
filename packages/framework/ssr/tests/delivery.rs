//! The same matched route chooses the HTML and the point at which the app takes over.

use nativeview_backend_web::WebBackend;
use nativeview_ssr::{
    replay_page_script_csp, HydrationMode, HydrationStrategy, ReactiveSsr, RenderMode,
    RouteDelivery, SsrPageOptions, WebHydrationMode, HYDRATE_SCRIPT_CSP,
};
use nativeview_view::Text;

fn page(render: RenderMode, hydration: HydrationStrategy) -> SsrPageOptions {
    SsrPageOptions::new("workspace", WebBackend::new)
        .with_async_boot_src("/boot.js?a=1&b=2")
        .with_route(&render, |render| RouteDelivery {
            render: *render,
            hydration,
        })
}

#[test]
fn static_and_client_routes_never_run_a_request_factory() {
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    for mode in [RenderMode::Ssg, RenderMode::Spa, RenderMode::Ssr] {
        let generated = calls.clone();
        let options = page(mode, HydrationStrategy::Load)
            .prerender(move || {
                generated.set(generated.get() + 1);
                Text("prebuilt")
            })
            .unwrap();
        for _ in 0..2 {
            let count = calls.clone();
            let html = ReactiveSsr::render_to_string(&options, move || {
                count.set(count.get() + 1);
                Text("requested")
            })
            .unwrap();
            assert_eq!(html.contains("prebuilt"), mode == RenderMode::Ssg);
            assert_eq!(html.contains("requested"), mode == RenderMode::Ssr);
            assert_eq!(options.generated_html().is_some(), mode == RenderMode::Ssg);
            assert!(html.contains("type=\"module\" async src=\"/boot.js?a=1&amp;b=2\""));
        }
    }
    assert_eq!(calls.get(), 3);
    assert!(
        ReactiveSsr::render_to_string(&page(RenderMode::Ssg, HydrationStrategy::Load), || Text(
            "private"
        ))
        .is_err()
    );
}

#[test]
fn forbidden_cannot_reuse_protected_html() {
    let options = page(RenderMode::Ssg, HydrationStrategy::Load)
        .prerender(|| Text("protected"))
        .unwrap()
        .forbidden();
    assert_eq!(options.status.as_u16(), 403);
    let html = ReactiveSsr::render_to_string(&options, || Text("access denied")).unwrap();
    assert!(html.contains("access denied"));
    assert!(!html.contains("protected"));
}

#[test]
fn delayed_boot_arms_one_queue_before_startup_and_respects_static_documents() {
    for (strategy, label) in [
        (HydrationStrategy::Paint, "paint"),
        (HydrationStrategy::Intent, "intent"),
    ] {
        let options = page(RenderMode::Ssr, strategy).with_style_nonce("request-nonce");
        let html = ReactiveSsr::render_to_string(&options, || Text("hi")).unwrap();
        let replay = html
            .find("data-nv-replay data-nv-early-link-taps nonce=\"request-nonce\"")
            .unwrap();
        let boot = html.find(&format!("data-nv-boot-strategy=\"{label}\"")).unwrap();
        assert!(replay < boot);
        assert!(html.contains("data-src=\"/boot.js?a=1&amp;b=2\""));
        assert!(!html.contains("type=\"module\" async"));
        assert_eq!(html.matches("data-nv-replay").count(), 1);
        let options = options.with_hydration_mode(WebHydrationMode::Static);
        let html = ReactiveSsr::render_to_string(&options, || Text("hi")).unwrap();
        assert!(!html.contains("data-nv-replay"));
        assert!(!html.contains("data-nv-boot-strategy="));
    }
}

#[test]
fn empty_spa_mount_never_waits_for_interaction_and_mutations_invalidate_static_bytes() {
    let spa = page(RenderMode::Spa, HydrationStrategy::Intent);
    let html = ReactiveSsr::render_to_string(&spa, || Text("private")).unwrap();
    assert!(html.contains("type=\"module\" async"));
    assert!(!html.contains("data-nv-boot-strategy=\"intent\""));
    let cached = page(RenderMode::Ssg, HydrationStrategy::Intent)
        .with_async_boot_src("  /boot.js  ")
        .prerender(|| Text("one")).unwrap();
    let html = std::str::from_utf8(cached.generated_html().unwrap()).unwrap();
    assert!(html.contains("data-src=\"/boot.js\""));
    for changed in [
        cached.clone().with_style_nonce("new"),
        cached.clone().with_hydration_mode(WebHydrationMode::Static),
        cached.with_title("Two"),
    ] {
        assert!(changed.generated_html().is_none());
        assert!(ReactiveSsr::render_to_string(&changed, || Text("stale")).is_err());
    }
}

#[test]
fn hydrate_script_csp_matches_sha256_of_inline_script_and_delivery_builders_work() {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};

    let digest = Sha256::digest(include_str!("../src/hydrate.js").as_bytes());
    let expected = format!(
        "'sha256-{}'",
        base64::engine::general_purpose::STANDARD.encode(digest)
    );
    assert_eq!(
        HYDRATE_SCRIPT_CSP, expected,
        "HYDRATE_SCRIPT_CSP must stay in sync with src/hydrate.js"
    );

    let intent_page = SsrPageOptions::new("Builders", WebBackend::new)
        .with_async_boot_src("/app.js")
        .with_render_mode(RenderMode::Ssr)
        .with_hydration_strategy(HydrationMode::Intent);
    let html = ReactiveSsr::render_to_string(&intent_page, || Text("hello")).unwrap();
    assert!(html.contains("data-nv-early-link-taps"));
    assert!(html.contains("data-nv-boot-strategy=\"intent\""));
    assert!(html.contains(include_str!("../src/hydrate.js")));

    let paint_page = SsrPageOptions::new("Paint", WebBackend::new)
        .with_async_boot_src("/app.js")
        .with_delivery(RouteDelivery {
            render: RenderMode::Ssr,
            hydration: HydrationMode::Paint,
        });
    let paint_html = ReactiveSsr::render_to_string(&paint_page, || Text("paint")).unwrap();
    assert!(paint_html.contains("data-nv-boot-strategy=\"paint\""));

    // Verify `replay_page_script_csp()` matches the exact SHA-256 of the emitted inline replay script.
    let marker = "data-nv-early-link-taps>";
    let start = html.find(marker).expect("inline replay script") + marker.len();
    let end = start + html[start..].find("</script>").expect("replay script close");
    let replay_digest = Sha256::digest(&html.as_bytes()[start..end]);
    let expected_replay = format!(
        "'sha256-{}'",
        base64::engine::general_purpose::STANDARD.encode(replay_digest)
    );
    assert_eq!(
        replay_page_script_csp(),
        expected_replay,
        "replay_page_script_csp() must match the emitted inline replay script body"
    );
}
