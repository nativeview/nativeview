//! Navigation tree traversal and locale-preserving route helpers for
//! [`crate::state::DocsAppState`].

use nativeview_mdx::NavNode;

use crate::route::DocsRoute;
use crate::state::DocsAppState;

impl DocsAppState {
    /// Converts a compiled content route (e.g. `"/guides/billing"`, `"/de/guides/auth"`) or an
    /// already-prefixed docs route (e.g. `"/docs/modules/websocket"`, `"/docs/de/guides/auth"`)
    /// into a public [`DocsRoute`] preserving the currently active human locale (`self.locale`).
    ///
    /// Strips `docs_prefix` (preserving exact segment boundaries) BEFORE stripping/applying the
    /// locale prefix so links like `"/docs/modules/websocket"` under `"de"` resolve to
    /// `"/docs/de/modules/websocket"` rather than `"/docs/de/docs/modules/websocket"`.
    #[must_use]
    pub fn localized_route_for_content(&self, content_route: &str) -> DocsRoute {
        if self.config.locales.is_empty() {
            return self.config.docs_route_for_content(content_route);
        }
        let stripped_docs = self
            .config
            .content_route_for(content_route)
            .unwrap_or_else(|| nativeview_mdx::normalize_route(content_route));
        let (_, unlocalized) =
            crate::locale::strip_locale_prefix(&stripped_docs, &self.config.locales);
        self.config.localized_docs_route(&self.locale, &unlocalized)
    }

    /// Maps a section or navigation target route into a public [`DocsRoute`] preserving active
    /// human locale for routes inside `docs_prefix`, while leaving custom-page destinations (such
    /// as `"/examples"`, `"/demos"`, `"/"`) unchanged.
    #[must_use]
    pub fn localized_public_route(&self, raw_route: &str) -> DocsRoute {
        let norm = DocsRoute::new(raw_route);
        if self.custom_pages.contains(norm.as_str()) {
            return norm;
        }
        if self.config.content_route_for(norm.as_str()).is_some() {
            self.localized_route_for_content(norm.as_str())
        } else {
            norm
        }
    }
}

pub(crate) fn find_breadcrumbs(
    nodes: &[NavNode],
    target_route: &str,
    trail: &mut Vec<(String, String)>,
) -> bool {
    for node in nodes {
        match node {
            NavNode::Page { title, route, .. } if route == target_route => {
                trail.push((title.clone(), route.clone()));
                return true;
            }
            NavNode::Folder {
                title,
                index_route,
                children,
                ..
            } => {
                let folder_route = index_route.clone().unwrap_or_default();
                if index_route.as_deref() == Some(target_route) {
                    trail.push((title.clone(), folder_route));
                    return true;
                }
                trail.push((title.clone(), folder_route));
                if find_breadcrumbs(children, target_route, trail) {
                    return true;
                }
                trail.pop();
            }
            _ => {}
        }
    }
    false
}

#[cfg(all(test, feature = "compile"))]
mod tests {
    use std::sync::Arc;

    use nativeview_mdx::{CompileOptions, SiteSource, compile_site};

    use crate::{
        CustomPageRegistry, DocsAppState, DocsHostServices, DocsLocaleConfig, DocsRoute,
        DocsSiteConfig, DocsViewport, PlaygroundRegistry,
    };

    #[test]
    fn localized_route_for_content_handles_bare_prefixed_and_already_localized_routes() {
        let mut src = SiteSource::new();
        src.insert("index.mdx", "---\ntitle: Home\n---\n\nHome.");
        src.insert("modules/websocket.mdx", "---\ntitle: WS\n---\n\nWS.");
        src.insert("de/guides/auth.mdx", "---\ntitle: Auth\n---\n\nDE.");
        let site = Arc::new(compile_site(&src, &CompileOptions::default()));

        let mut custom = CustomPageRegistry::new();
        custom.register("/examples", || nativeview_view::Node::new());
        let cfg = DocsSiteConfig::new("Docs")
            .with_docs_prefix("/docs")
            .with_locales(
                vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()],
                "en",
            );
        let mut state = DocsAppState::new_with_pages(
            cfg,
            site,
            Arc::new(PlaygroundRegistry::new()),
            Arc::new(custom),
            DocsHostServices::new(),
            DocsRoute::new("/docs/de"),
            DocsViewport::desktop_default(),
        );
        state.switch_locale("de");

        // Bare content path
        assert_eq!(
            state.localized_route_for_content("/modules/websocket").as_str(),
            "/docs/de/modules/websocket"
        );
        // Already-public docs-prefixed path must NOT double-prefix `/docs/de/docs/...`
        assert_eq!(
            state.localized_route_for_content("/docs/modules/websocket").as_str(),
            "/docs/de/modules/websocket"
        );
        assert_eq!(state.localized_route_for_content("/docs").as_str(), "/docs/de");
        // Already-localized paths (both active locale and default locale)
        assert_eq!(
            state.localized_route_for_content("/docs/de/guides/auth").as_str(),
            "/docs/de/guides/auth"
        );
        assert_eq!(
            state.localized_route_for_content("/docs/en/guides/auth").as_str(),
            "/docs/de/guides/auth"
        );
        // Segment boundary check: `/docs2/foo` is not under `/docs`
        assert_eq!(
            state.localized_route_for_content("/docs2/foo").as_str(),
            "/docs/de/docs2/foo"
        );
        // Section/custom-page helper keeps `/examples` unchanged while localizing `/docs/modules`
        assert_eq!(state.localized_public_route("/examples").as_str(), "/examples");
        assert_eq!(
            state.localized_public_route("/docs/modules").as_str(),
            "/docs/de/modules"
        );
        assert_eq!(state.localized_public_route("/docs").as_str(), "/docs/de");

        // Switching back to default unprefixed English removes `/de` cleanly
        state.switch_locale("en");
        assert_eq!(
            state.localized_route_for_content("/docs/de/modules/websocket").as_str(),
            "/docs/modules/websocket"
        );
    }
}
