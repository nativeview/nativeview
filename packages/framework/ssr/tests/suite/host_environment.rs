//! SSR renders as the Web DOM host it targets: controls see the web backend's toolkit and
//! realized tables, so a server-rendered page hydrates without mismatches under any
//! `PresentationPolicy`.

use nativeview_abi::SurfaceId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::Viewport;
use nativeview_primitives::{PresentationPolicy, PresentationPolicyProvider};
use nativeview_ssr::{ReactiveSsr, SsrPageOptions};
use nativeview_ui::Switch;
use nativeview_view::{view, View};

const VIEWPORT: Viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };

fn register(registry: &mut WebTableRegistry) {
    registry.register(nativeview_toggle_web::ToggleWebSystem::new());
}

fn web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    register(backend.table_registry_mut());
    backend
}

fn page(policy: PresentationPolicy) -> impl View {
    view! {
        PresentationPolicyProvider(policy: policy) {
            Switch(checked: true, label: "Wi-Fi")
        }
    }
}

/// Whether `markup` holds the web native leaf of `Switch` (`<input type="checkbox">`), ignoring
/// the document's stylesheets.
fn has_native_leaf(markup: &str) -> bool {
    let body = markup.find("<body").map_or(markup, |at| &markup[at..]);
    body.contains("<input")
}

/// The SSR document's body (assertion messages).
fn body(html: &str) -> &str {
    html.find("<body").map_or(html, |at| &html[at..])
}

/// Server-renders `page(policy)`, hydrates it the way the browser client mounts an app
/// (`WebAppSession` reporting the web host environment), and returns `(server html, client html,
/// mismatches)`.
fn ssr_then_hydrate(policy: PresentationPolicy) -> (String, String, usize) {
    let html = ReactiveSsr::render_to_string(&SsrPageOptions::new("Switch", web_backend), move || page(policy))
        .expect("SSR render");
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || page(policy));
    let mut client =
        WebAppSession::new_reactive(SurfaceId::ROOT, app, register, WebBackend::hydrate_from_streaming_html(&html), VIEWPORT);
    client.render_initial().expect("hydrate");
    let report = client.backend().hydration_report();
    assert!(report.hydrated, "the client hydrated the SSR document");
    (html, client.render_html(), report.mismatches.len() + report.replaced_nodes as usize)
}

#[test]
fn native_policy_server_renders_the_web_native_leaf_and_hydrates_cleanly() {
    let (html, client, mismatches) = ssr_then_hydrate(PresentationPolicy::NATIVE);
    assert!(has_native_leaf(&client), "the web host realizes nv.toggle: {client}");
    assert!(has_native_leaf(&html), "SSR rendered the native leaf: {}", body(&html));
    assert_eq!(mismatches, 0, "SSR output matches hydration: {}", body(&html));
}

#[test]
fn adaptive_policy_stays_drawn_on_the_server_and_the_client() {
    let (html, client, mismatches) = ssr_then_hydrate(PresentationPolicy::ADAPTIVE);
    assert!(!has_native_leaf(&client), "ADAPTIVE draws on the Web DOM toolkit: {client}");
    assert!(!has_native_leaf(&html), "SSR drew the switch: {}", body(&html));
    assert!(html.contains("role=\"switch\""), "{}", body(&html));
    assert_eq!(mismatches, 0, "{}", body(&html));
}
