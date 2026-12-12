//! Native SSR rendering helpers and verification tests for `WebElement` + `WebElementWebSystem`.

use nativeview_backend_web::WebBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::Accessibility;
use nativeview_view::ReactiveSurface;
use nativeview_web_element::{WebElement, WebElementAttrs};
use nativeview_web_element_web::WebElementWebSystem;

use crate::app::WebElementShowcaseApp;

fn create_ssr_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    backend.table_registry_mut().register(WebElementWebSystem);
    backend
}

/// Renders [`WebElementShowcaseApp`] to an SSR HTML fragment using [`WebBackend`] and
/// [`WebElementWebSystem`].
pub fn render_showcase_ssr() -> String {
    let store = ReactiveSurface::render_to_store(|| WebElementShowcaseApp::builder().build());
    let backend = create_ssr_backend();
    backend.render_html(&store)
}

/// Renders a single [`WebElement`] child node under `NodeId::ROOT` through [`WebBackend`] +
/// [`WebElementWebSystem`] (with an optional core `Accessibility::label` for ownership tests).
pub fn render_custom_element_ssr(
    tag: &str,
    attrs: Vec<(String, String)>,
    core_aria_label: Option<&str>,
) -> String {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    let attr_res = WebElementAttrs::from_pairs(attrs);
    tx.edit::<WebElement>(node).tag(tag).attrs(Some(&attr_res));
    if let Some(label) = core_aria_label {
        tx.edit::<Accessibility>(node).label(label);
    }
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let backend = create_ssr_backend();
    backend.renderer().render_ssr(&store, node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        CORE_FALLBACK_ARIA_LABEL, ELEMENT_OWNED_ARIA_LABEL, STATUS_CARD_TAG, STATUS_CARD_TEST_ID,
        StatusTone, build_status_card_attrs,
    };

    #[test]
    fn showcase_ssr_emits_custom_tag_safe_attrs_and_strips_onclick() {
        let html = render_showcase_ssr();
        let open_prefix = format!("<{STATUS_CARD_TAG} ");
        let close_tag = format!("</{STATUS_CARD_TAG}>");
        let start = html
            .find(&open_prefix)
            .expect("expected <nv-status-card> open tag in SSR output");
        let end = html[start..]
            .find(&close_tag)
            .map(|offset| start + offset + close_tag.len())
            .expect("expected </nv-status-card> close tag in SSR output");
        let card_html = &html[start..end];

        assert!(card_html.contains(&format!("data-testid=\"{STATUS_CARD_TEST_ID}\"")));
        assert_eq!(card_html.matches(" class=\"").count(), 1);
        assert!(card_html.contains(" status-card is-idle\""));
        assert!(card_html.contains("tone=\"info\""));
        assert!(card_html.contains("label=\"Build queue idle\""));
        assert!(card_html.contains("count=\"0\""));
        assert!(card_html.contains("data-state=\"active\""));
        assert!(card_html.contains(&format!("aria-label=\"{ELEMENT_OWNED_ARIA_LABEL}\"")));
        assert!(
            !card_html.contains(CORE_FALLBACK_ARIA_LABEL),
            "element-owned aria-label must supersede core Accessibility::label in SSR: {card_html}"
        );
        assert!(
            !card_html.contains("onclick")
                && !html.contains("onclick=")
                && !html.contains("__nvUnsafeClick"),
            "unsafe onclick attribute must be stripped in SSR: {card_html}"
        );
    }

    #[test]
    fn exact_single_node_ssr_and_attribute_handoff() {
        let attrs = build_status_card_attrs(StatusTone::Success, 7, true);
        let pairs: Vec<(String, String)> = attrs.0.to_vec();
        let with_override =
            render_custom_element_ssr(STATUS_CARD_TAG, pairs, Some(CORE_FALLBACK_ARIA_LABEL));
        assert_eq!(
            with_override,
            format!(
                "<{STATUS_CARD_TAG} data-nv-id=\"2\" aria-label=\"{ELEMENT_OWNED_ARIA_LABEL}\" count=\"7\" data-state=\"active\" label=\"All checks passed\" tone=\"success\"></{STATUS_CARD_TAG}>"
            )
        );

        let attrs_released = build_status_card_attrs(StatusTone::Warning, 2, false);
        let released_pairs: Vec<(String, String)> = attrs_released.0.to_vec();
        let handed_back = render_custom_element_ssr(
            STATUS_CARD_TAG,
            released_pairs,
            Some(CORE_FALLBACK_ARIA_LABEL),
        );
        assert_eq!(
            handed_back,
            format!(
                "<{STATUS_CARD_TAG} data-nv-id=\"2\" count=\"2\" label=\"High memory pressure\" tone=\"warning\" aria-label=\"{CORE_FALLBACK_ARIA_LABEL}\"></{STATUS_CARD_TAG}>"
            )
        );
        assert!(!handed_back.contains("data-state"));
        assert!(!handed_back.contains("onclick"));
    }

    #[test]
    fn invalid_and_banned_tags_are_rejected_and_fall_back_to_div() {
        for bad_tag in ["script", "iframe", "style", "svg", "1bad", "bad tag", ""] {
            let html = render_custom_element_ssr(
                bad_tag,
                vec![
                    ("tone".to_owned(), "info".to_owned()),
                    ("onclick".to_owned(), "alert(1)".to_owned()),
                ],
                None,
            );
            assert!(
                html.starts_with("<div data-nv-id=\"2\""),
                "rejected tag {bad_tag:?} must fall back to <div>, got: {html}"
            );
            assert!(html.ends_with("</div>"));
            assert!(!html.contains("onclick"));
            assert!(html.contains("tone=\"info\""));
        }
    }
}
