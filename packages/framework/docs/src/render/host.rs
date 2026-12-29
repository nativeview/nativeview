//! [`DocsMarkdownHost`] bridging `nativeview-docs` (`DocsState`, `DocsRoute`, API symbol links,
//! `LiveDemoView`, scroll-spy heading tracking, themed docs SVGs, and timed clipboard copy reset)
//! into `nativeview-markdown`'s [`MarkdownHostContext`] extension seam.

use std::rc::Rc;
use std::sync::Arc;

use nativeview_island::IslandTrigger;
use nativeview_markdown::{
    CodeReference, MarkdownHost, MarkdownHostContext, ResolvedMarkdownImage, ResolvedMarkdownLink,
    provide_markdown_host_context,
};
use nativeview_mdx::{ApiLanguage, Block, CodeHighlighter, ComponentNode, PropValue};
use nativeview_view::{AnyView, Prop, View, component};

use crate::api_view::code_links::{code_link_view, page_scope, resolve_code_links};
use crate::api_view::popover::{ApiSymbol, api_inline_code_link};
use crate::api_view::{repo_file_link, repo_file_url};
use crate::primitives::lang::{
    lang_group_selection, language_for_label, parse_lang_only_list, LangOnly, LangTabs,
    LANG_ONLY_TAG, LANG_TABS_TAG,
};
use crate::registry::DocsComponentContext;
use crate::render::live_demo::{LiveDemoView, ModuleBentoView};
use crate::route::DocsRoute;
use crate::shell::{icons, route_test_id_slug};
use crate::state::{DocsState, navigate_to_target};
use crate::tokens::icon;

/// [`MarkdownHost`] adapter backed by a mounted [`DocsState`].
#[derive(Clone, Copy)]
pub struct DocsMarkdownHost {
    state: DocsState,
}

impl DocsMarkdownHost {
    /// Creates a [`MarkdownHostContext`] backed by `state`.
    #[must_use]
    pub fn context(state: DocsState) -> MarkdownHostContext {
        MarkdownHostContext::new(Self { state })
    }
}

impl MarkdownHost for DocsMarkdownHost {
    fn resolve_link(&self, raw_href: &str) -> ResolvedMarkdownLink {
        let config = self.state.config();
        let target = DocsRoute::parse_link_target(raw_href).map(|(route, anchor)| {
            let mapped = route
                .map(|r| self.state.with_untracked(|s| s.localized_route_for_content(r.as_str())));
            (mapped, anchor)
        });
        let href = match &target {
            Some((Some(route), Some(anchor))) => {
                format!("{}#{anchor}", config.resolve_href(route.as_str()))
            }
            Some((Some(route), None)) => config.resolve_href(route.as_str()),
            Some((None, Some(anchor))) => format!("#{anchor}"),
            _ => raw_href.to_owned(),
        };
        let test_id = target.as_ref().and_then(|(route, _)| {
            route
                .as_ref()
                .map(|r| format!("docs-inline-link-{}", route_test_id_slug(r.as_str())))
        });
        ResolvedMarkdownLink {
            href,
            is_hard_nav: target.is_none(),
            test_id,
        }
    }

    fn on_link(&self, raw_href: &str) -> bool {
        if let Some((route, anchor)) = DocsRoute::parse_link_target(raw_href) {
            let mapped = route
                .map(|r| self.state.with_untracked(|s| s.localized_route_for_content(r.as_str())));
            navigate_to_target(self.state, mapped, anchor);
            return true;
        }
        false
    }

    fn on_anchor(&self, anchor_id: &str) -> bool {
        navigate_to_target(self.state, None, Some(anchor_id.to_owned()));
        true
    }

    fn on_heading_layout(&self, heading_id: &str, y: f32) {
        self.state.record_heading_layout(heading_id, y);
    }

    fn resolve_image(&self, raw_url: &str) -> ResolvedMarkdownImage {
        let resolved = self.state.with_untracked(|st| resolve_docs_image_url(&st.config, raw_url));
        if let Some((dark_url, light_url)) = themed_docs_image_variants(&resolved) {
            ResolvedMarkdownImage::themed(resolved, dark_url, light_url)
        } else {
            ResolvedMarkdownImage::single(resolved)
        }
    }

    fn test_id_prefix(&self) -> &'static str {
        "docs"
    }

    fn bold_weight(&self) -> u16 {
        600
    }

    fn code_copy_icon(&self, copied: bool) -> Option<AnyView> {
        if copied {
            Some(AnyView::new(icon(icons::CHECK, 14.0, |t| t.status.success.text)))
        } else {
            Some(AnyView::new(icon(icons::COPY, 14.0, |t| t.text.secondary)))
        }
    }

    fn heading_anchor_icon(&self) -> Option<AnyView> {
        Some(AnyView::new(icon(icons::LINK, 15.0, |t| t.text.tertiary)))
    }

    fn inline_code_revision(&self) -> u64 {
        let rev = self.state.signals.api_index_rev().get();
        let lang = u64::from(self.state.language().as_u8());
        rev.wrapping_shl(3) | lang
    }

    /// Links inline code that names a repository file (to the repository host) or resolves to an
    /// API item in the page's scope (with a quick-doc card); any other code stays a plain run
    /// inside the paragraph text. Paragraphs re-render on `api_index_rev` and `language`, so code
    /// upgrades to a link once the API index loads or the reader switches SDK language.
    fn render_inline_code(&self, code: &str, font_size: Prop<u32>) -> Option<AnyView> {
        let state = self.state;
        if let Some(url) =
            state.with_untracked(|s| repo_file_url(s.config.github_repo_url.as_deref()?, code))
        {
            return Some(repo_file_link(url, code.to_owned(), font_size));
        }
        let symbol = state.with_untracked(|s| {
            let content_route = s.config.content_route_for(s.active_route.as_str());
            let language = s.language();
            s.current_page()
                .and_then(|page| page.code_refs.as_ref())
                .and_then(|stored| stored.inline_code(&s.api_index, language, code))
                .unwrap_or_else(|| {
                    s.api_index
                        .resolve_inline_code(code, &page_scope(s, language))
                })
                .filter(|link| {
                    !(content_route.as_deref() == Some(link.route.as_str())
                        && link.anchor.is_none())
                })
                .map(|link| ApiSymbol::from_link(s, &link))
        })?;
        Some(api_inline_code_link(
            state,
            code.to_owned(),
            font_size,
            symbol,
        ))
    }

    /// Links identifiers of code blocks across all supported SDK languages to their API pages,
    /// crates, and official standard-library docs.
    fn code_references(&self, lang: Option<&str>, code: &str) -> Vec<CodeReference> {
        let Some(api_lang) = lang.and_then(ApiLanguage::parse) else {
            return Vec::new();
        };
        let state = self.state;
        resolve_code_links(state, api_lang, code)
            .into_iter()
            .map(|link| {
                let target = link.target;
                CodeReference {
                    range: link.range,
                    wrap: Rc::new(move |token| code_link_view(state, target.clone(), token, true)),
                }
            })
            .collect()
    }

    fn is_code_copied(&self, key: &str) -> Option<bool> {
        Some(self.state.is_code_copied(key))
    }

    fn copy_code(&self, key: &str, code: &str) -> bool {
        let _ = self.state.copy_code(key, code);
        true
    }

    /// `<LangTabs>` groups show the site-wide SDK language; other groups keep their own tab.
    fn active_tab(&self, group: &str, fallback: &str) -> Option<String> {
        match lang_group_selection(group, self.state.language()) {
            Some(label) => Some(label.to_owned()),
            None => Some(self.state.active_tab(group, fallback)),
        }
    }

    fn set_active_tab(&self, group: &str, next: String) -> bool {
        match language_for_label(&next).filter(|_| lang_group_selection(group, self.state.language()).is_some()) {
            Some(language) => self.state.set_language(language),
            None => self.state.set_active_tab(group.to_owned(), next),
        }
        true
    }

    fn render_demo(
        &self,
        id: String,
        hydrate: IslandTrigger,
        height: Option<u32>,
        title: Option<String>,
        code_override: Option<String>,
        fallback_blocks: Vec<Block>,
        scope_key: String,
    ) -> Option<AnyView> {
        Some(AnyView::new(LiveDemoView::new(
            id,
            hydrate,
            height,
            title,
            code_override,
            fallback_blocks,
            scope_key,
        )))
    }

    fn code_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.state
            .with_untracked(|st| st.config.code_highlighter.clone())
    }

    fn render_component(&self, comp: &ComponentNode, scope_key: &str) -> Option<AnyView> {
        let custom = self
            .state
            .with_untracked(|s| s.config.custom_components.get(comp.name.as_str()).cloned());
        if let Some(renderer) = custom {
            let ctx = DocsComponentContext {
                state: self.state,
                component: comp,
                scope_key,
            };
            if let Some(view) = renderer.try_render(&ctx) {
                return Some(view);
            }
        }
        let prop = |name: &str| match comp.prop(name) {
            Some(PropValue::String(s)) => Some(s.clone()),
            _ => None,
        };
        let hydrate = |default| {
            prop("hydrate")
                .and_then(|s| IslandTrigger::parse(&s))
                .unwrap_or(default)
        };
        match comp.name.as_str() {
            "ModuleBento" => Some(AnyView::new(ModuleBentoView::new(
                prop("id").unwrap_or_else(|| "module".to_owned()),
                hydrate(IslandTrigger::Visible),
            ))),
            LANG_TABS_TAG => Some(AnyView::new(LangTabs::new(comp.children.clone(), scope_key.to_owned()))),
            LANG_ONLY_TAG => {
                let languages = prop("lang")
                    .as_deref()
                    .and_then(|raw| parse_lang_only_list(raw).ok())
                    .unwrap_or_default();
                Some(AnyView::new(LangOnly::new(
                    languages,
                    comp.children.clone(),
                    scope_key.to_owned(),
                )))
            }
            _ => None,
        }
    }
}

/// Provides [`DocsMarkdownHost`] as the ambient [`MarkdownHostContext`] for descendants of
/// [`crate::DocsShell`].
#[component]
pub fn DocsMarkdownHostProvider(
    /// Mounted documentation state backing the host hooks.
    state: DocsState,
    /// Descendant views.
    children: AnyView,
) -> impl View {
    provide_markdown_host_context(DocsMarkdownHost::context(state));
    children
}

/// Strips a configured same-origin `http(s)://<host>` prefix from `url`, returning the leading
/// path + query/fragment remainder when `url` matches `origin` (matching either `https://` or
/// `http://` of the same authority).
fn strip_same_origin<'a>(url: &'a str, origin: &str) -> Option<&'a str> {
    let origin = origin.trim().trim_end_matches('/');
    let host = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    if host.is_empty() {
        return None;
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let after_host = rest.strip_prefix(host)?;
    if after_host.is_empty() || after_host.starts_with('/') {
        Some(after_host)
    } else {
        None
    }
}

/// Rewrites same-origin `<site_url>/.../assets/...` (and any configured
/// [`crate::DocsSiteConfig::asset_origins`]) URLs to `/assets/...` and delegates base-path
/// prefixing, path-segment boundary checking, and `asset://` passthrough to
/// [`crate::DocsSiteConfig::resolve_asset_href`].
fn resolve_docs_image_url(config: &crate::DocsSiteConfig, url: &str) -> String {
    let trimmed = url.trim();
    let origins = config
        .site_url
        .iter()
        .chain(config.asset_origins.iter());
    for origin in origins {
        if let Some(rest) = strip_same_origin(trimmed, origin) {
            let path_part = rest.split(['?', '#']).next().unwrap_or(rest);
            if rest.starts_with("/assets/") {
                return config.resolve_asset_href(rest);
            }
            if let Some(idx) = path_part.find("/assets/") {
                return config.resolve_asset_href(&rest[idx..]);
            }
        }
    }
    config.resolve_asset_href(trimmed)
}

fn themed_docs_image_variants(url: &str) -> Option<(String, String)> {
    if let Some(idx) = url.find("/assets/docs/bento/") {
        let (prefix, rest) = (
            &url[..idx + "/assets/docs/bento/".len()],
            &url[idx + "/assets/docs/bento/".len()..],
        );
        let stem = rest.strip_suffix(".svg")?;
        if stem.is_empty()
            || stem.contains('/')
            || stem.ends_with("-dark")
            || stem.ends_with("-light")
            || stem.ends_with("-og")
        {
            return None;
        }
        return Some((
            format!("{prefix}{stem}-dark.svg"),
            format!("{prefix}{stem}-light.svg"),
        ));
    }

    let idx = url.find("/assets/docs/")?;
    let (prefix, rest) = (
        &url[..idx + "/assets/docs/".len()],
        &url[idx + "/assets/docs/".len()..],
    );
    let stem = rest.strip_suffix(".svg")?;
    if stem.is_empty()
        || stem.contains('/')
        || stem == "logo"
        || stem == "favicon"
        || stem.ends_with("-dark")
        || stem.ends_with("-light")
    {
        return None;
    }
    Some((
        format!("{prefix}{stem}-dark.svg"),
        format!("{prefix}{stem}-light.svg"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_themed_docs_image_pairs() {
        assert_eq!(
            themed_docs_image_variants("/assets/docs/module-camera.svg"),
            Some((
                "/assets/docs/module-camera-dark.svg".into(),
                "/assets/docs/module-camera-light.svg".into(),
            ))
        );
        assert_eq!(
            themed_docs_image_variants("https://nativeview.org/assets/docs/module-gauge.svg"),
            Some((
                "https://nativeview.org/assets/docs/module-gauge-dark.svg".into(),
                "https://nativeview.org/assets/docs/module-gauge-light.svg".into(),
            ))
        );
        assert_eq!(
            themed_docs_image_variants("/assets/docs/bento/camera.svg"),
            Some((
                "/assets/docs/bento/camera-dark.svg".into(),
                "/assets/docs/bento/camera-light.svg".into(),
            ))
        );
        assert_eq!(
            themed_docs_image_variants("/nv/assets/docs/bento/camera.svg"),
            Some((
                "/nv/assets/docs/bento/camera-dark.svg".into(),
                "/nv/assets/docs/bento/camera-light.svg".into(),
            ))
        );
        assert_eq!(themed_docs_image_variants("/assets/docs/bento/camera-dark.svg"), None);
        assert_eq!(themed_docs_image_variants("/assets/docs/bento/camera-og.png"), None);
        assert_eq!(themed_docs_image_variants("/assets/docs/logo.svg"), None);
        assert_eq!(themed_docs_image_variants("/assets/docs/hero-dark.svg"), None);
    }
    #[test]
    fn resolve_docs_image_url_rewrites_same_origin_and_delegates_to_resolve_asset_href() {
        let root = crate::DocsSiteConfig::new("Acme").with_site_url("https://docs.acme.test");
        let prefixed = crate::DocsSiteConfig::new("Acme")
            .with_site_url("https://docs.acme.test")
            .with_base_path("/nv");

        assert_eq!(
            resolve_docs_image_url(&prefixed, "/assets/docs/module-camera.svg"),
            "/nv/assets/docs/module-camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&root, "/assets/docs/module-camera.svg"),
            "/assets/docs/module-camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&root, "https://docs.acme.test/assets/docs/bento/camera.svg"),
            "/assets/docs/bento/camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&prefixed, "https://docs.acme.test/assets/docs/bento/camera.svg"),
            "/nv/assets/docs/bento/camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&prefixed, "https://docs.acme.test/nv/assets/docs/bento/camera.svg"),
            "/nv/assets/docs/bento/camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&root, "https://docs.acme.test/preview/assets/docs/bento/camera.svg"),
            "/assets/docs/bento/camera.svg"
        );
        assert_eq!(
            resolve_docs_image_url(&prefixed, "https://example.com/assets/docs/bento/camera.svg"),
            "https://example.com/assets/docs/bento/camera.svg"
        );
        // Path-segment boundary: `/nv` must not match `/nv-assets/a.png`.
        assert_eq!(
            resolve_docs_image_url(&prefixed, "/nv-assets/a.png"),
            "/nv/nv-assets/a.png"
        );
        assert_eq!(
            resolve_docs_image_url(&prefixed, "/nv/assets/a.png"),
            "/nv/assets/a.png"
        );
        // Bundled `asset://` URIs pass through untouched.
        assert_eq!(
            resolve_docs_image_url(&prefixed, "asset://icons/logo.png"),
            "asset://icons/logo.png"
        );
        assert_eq!(
            resolve_docs_image_url(&root, "ASSET://icons/logo.png"),
            "ASSET://icons/logo.png"
        );
    }
}
