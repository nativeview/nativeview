//! Verifies `ReactiveSsr` installs `MountBudget::EAGER` so `ProgressiveMount` and `Deferred`
//! always emit 100% complete HTML on Frame 1.

use nativeview_backend_web::WebBackend;
use nativeview_ssr::{ReactiveSsr, SsrPageOptions};
use nativeview_view::{Deferred, Node, ProgressiveMount, Text};

#[test]
fn reactive_ssr_mounts_progressive_and_deferred_eagerly() {
    let page = SsrPageOptions::new("Progressive SSR", WebBackend::new);
    let html = ReactiveSsr::render_to_string(&page, || {
        Node::new()
            .child(ProgressiveMount::new(0usize..40, |n, _| {
                Text(format!("block-{n}"))
            }))
            .child(Deferred::new(|| Text("deferred-body")).fallback(|| Text("loading-skeleton")))
    })
    .expect("SSR render succeeds");

    assert!(html.contains("block-0"), "missing first block in SSR HTML");
    assert!(html.contains("block-39"), "missing last block in SSR HTML");
    assert!(html.contains("deferred-body"), "missing deferred body in SSR HTML");
    assert!(
        !html.contains("loading-skeleton"),
        "SSR must not render deferred fallback"
    );
}
