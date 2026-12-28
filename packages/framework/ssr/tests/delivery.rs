//! The same matched route chooses the HTML and the point at which the app takes over.

use nativeview_backend_web::WebBackend;
use nativeview_ssr::{
    HydrationStrategy, ReactiveSsr, RenderMode, RouteDelivery, SsrPageOptions, WebHydrationMode,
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
