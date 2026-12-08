//! Native SSR rendering helper and regression tests for the `nativeview-web-html` showcase.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_view::ReactiveSurface;
use nativeview_web_html_web::register_web_html_systems;

use crate::app::ShowcaseApp;

/// Renders the initial SSR HTML snapshot for [`ShowcaseApp`] with all `nativeview-web-html-web`
/// systems registered.
pub fn render_showcase_ssr_html() -> String {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ShowcaseApp::builder().build());
    let _ = surface.reconcile_frame(FrameId(1));

    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());
    backend
        .commit(surface.store(), surface.last_changes())
        .expect("commit web-html showcase to WebBackend");
    backend.render_html(surface.store())
}

#[cfg(test)]
mod tests {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_web_html::{FormMethod, HtmlForm};
    use nativeview_web_html_web::register_web_html_systems;

    use super::render_showcase_ssr_html;

    #[test]
    fn ssr_emits_all_semantic_tags_attrs_raw_html_and_stream_boundaries() {
        let html = render_showcase_ssr_html();

        assert!(html.contains("<nav "), "expected <nav> landmark in SSR: {html}");
        assert!(html.contains("<dialog "), "expected <dialog> in SSR: {html}");
        assert!(html.contains("<details "), "expected <details> in SSR: {html}");
        assert!(html.contains("<summary "), "expected <summary> in SSR: {html}");
        assert!(html.contains("<form "), "expected <form> in SSR: {html}");
        assert!(
            html.contains(r#"action="/api/subscribe""#) && html.contains(r#"method="post""#),
            "expected safe form action and method in SSR: {html}"
        );
        assert!(html.contains("<button ") && html.contains(r#"type="submit""#));
        assert!(html.contains("<table ") && html.contains(r#"data-tier="starter""#));
        assert!(html.contains(r#"data-module="web-html""#));
        assert!(html.contains("<th ") && html.contains(r#"scope="col""#));
        assert!(html.contains(r#"colspan="2""#));
        assert!(
            html.contains("<article ") && html.contains("Trusted Fragment A:"),
            "expected RawHtml <article> fragment in SSR: {html}"
        );
        assert!(html.contains(r#"data-nv-suspense="details""#));
        assert!(html.contains(r#"data-nv-stream-slot="feed""#));
    }

    #[test]
    fn unsafe_form_javascript_action_is_stripped_in_ssr() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let form = tx.create();
        tx.set_children(NodeId::ROOT, &[form]);
        tx.edit::<HtmlForm>(form)
            .action("javascript:alert(1)")
            .method(Some(FormMethod::Post));
        tx.commit_into(&mut changes);

        let mut backend = WebBackend::new();
        register_web_html_systems(backend.table_registry_mut());
        backend.commit(&store, &changes).expect("commit unsafe form");
        let html = backend.render_html(&store);

        assert!(html.contains("<form "));
        assert!(
            !html.contains("javascript:"),
            "unsafe javascript: action must be stripped from SSR: {html}"
        );
    }
}
