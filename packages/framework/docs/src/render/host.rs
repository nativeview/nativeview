//! [`DocsMarkdownHost`] bridging `nativeview-docs` (`DocsState`, `DocsRoute`, `ApiInlineCodeLink`,
//! `LiveDemoView`, scroll-spy heading tracking, themed docs SVGs, and timed clipboard copy reset)
//! into `nativeview-markdown`'s [`MarkdownHostContext`] extension seam.

use std::sync::Arc;

use nativeview_island::IslandTrigger;
use nativeview_markdown::{
    provide_markdown_host_context, MarkdownHost, MarkdownHostContext, ResolvedMarkdownImage,
    ResolvedMarkdownLink,
};
use nativeview_mdx::{Block, CodeHighlighter, ComponentNode, PropValue};
use nativeview_view::{component, AnyView, Prop, View};

use crate::api_view::ApiInlineCodeLink;
use crate::render::live_demo::{LiveDemoView, ModuleBentoView, ModuleGuideHeroView};
use crate::route::DocsRoute;
use crate::shell::route_test_id_slug;
use crate::state::{navigate_to_target, DocsState};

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
            let mapped = route.map(|r| config.docs_route_for_content(r.as_str()));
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
        let config = self.state.config();
        if let Some((route, anchor)) = DocsRoute::parse_link_target(raw_href) {
            let mapped = route.map(|r| config.docs_route_for_content(r.as_str()));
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
        let base_path = self
            .state
            .with_untracked(|st| st.config.base_path.clone());
        let resolved = resolve_image_url(&base_path, raw_url);
        if let Some((dark_url, light_url)) = themed_docs_svg_variants(&resolved) {
            ResolvedMarkdownImage::themed(resolved, dark_url, light_url)
        } else {
            ResolvedMarkdownImage::single(resolved)
        }
    }

    fn test_id_prefix(&self) -> &'static str {
        "docs"
    }

    fn inline_code_revision(&self) -> u64 {
        self.state.signals.api_index_rev().get()
    }

    /// Links inline code that resolves to an API item; any other code stays a plain run inside
    /// the paragraph text. Paragraphs re-render on `api_index_rev`, so code upgrades to a link
    /// once the API index loads.
    fn render_inline_code(&self, code: &str, font_size: Prop<u32>) -> Option<AnyView> {
        let (kind, display_path, signature, summary, target_route, anchor, href) =
            self.state.with_untracked(|s| {
                let content_route = s.config.content_route_for(s.active_route.as_str());
                let preferred = content_route
                    .as_deref()
                    .and_then(|cr| s.api_index.preferred_crate_for_route(cr));
                s.api_index
                    .resolve_inline_code(code, preferred)
                    .filter(|link| {
                        !(content_route.as_deref() == Some(link.route.as_str())
                            && link.anchor.is_none())
                    })
                    .map(|link| {
                        let target_route = s.config.docs_route_for_content(&link.route);
                        let href = match &link.anchor {
                            Some(a) => {
                                format!("{}#{a}", s.config.resolve_href(target_route.as_str()))
                            }
                            None => s.config.resolve_href(target_route.as_str()),
                        };
                        (
                            link.item.kind,
                            link.display_path,
                            link.signature.to_owned(),
                            link.summary.to_owned(),
                            target_route,
                            link.anchor,
                            href,
                        )
                    })
            })?;
        Some(AnyView::new(ApiInlineCodeLink::new(
            code.to_owned(),
            font_size,
            kind,
            display_path,
            signature,
            summary,
            target_route,
            anchor,
            href,
        )))
    }

    fn is_code_copied(&self, key: &str) -> Option<bool> {
        Some(self.state.is_code_copied(key))
    }

    fn copy_code(&self, key: &str, code: &str) -> bool {
        let _ = self.state.copy_code(key, code);
        true
    }

    fn active_tab(&self, group: &str, fallback: &str) -> Option<String> {
        Some(self.state.active_tab(group, fallback))
    }

    fn set_active_tab(&self, group: &str, next: String) -> bool {
        self.state.set_active_tab(group.to_owned(), next);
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

    fn render_component(&self, comp: &ComponentNode, _scope_key: &str) -> Option<AnyView> {
        match comp.name.as_str() {
            "ModuleBento" => {
                let id = match comp.prop("id") {
                    Some(PropValue::String(s)) => s.clone(),
                    _ => "module".to_owned(),
                };
                let hydrate = match comp.prop("hydrate") {
                    Some(PropValue::String(s)) => IslandTrigger::parse(s),
                    _ => None,
                }
                .unwrap_or(IslandTrigger::Visible);
                Some(AnyView::new(ModuleBentoView::new(id, hydrate)))
            }
            "ModuleGuideHero" => {
                let id = match comp.prop("id") {
                    Some(PropValue::String(s)) => s.clone(),
                    _ => "guide".to_owned(),
                };
                let back = match comp.prop("back") {
                    Some(PropValue::String(s)) => Some(s.clone()),
                    _ => None,
                };
                let hydrate = match comp.prop("hydrate") {
                    Some(PropValue::String(s)) => IslandTrigger::parse(s),
                    _ => None,
                }
                .unwrap_or(IslandTrigger::Load);
                Some(AnyView::new(ModuleGuideHeroView::new(id, back, hydrate)))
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

fn resolve_image_url(base_path: &str, url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.starts_with('/') && !trimmed.starts_with("//") && !base_path.is_empty() {
        let base = base_path.trim_end_matches('/');
        if !trimmed.starts_with(base) {
            return format!("{base}{trimmed}");
        }
    }
    trimmed.to_string()
}

fn themed_docs_svg_variants(url: &str) -> Option<(String, String)> {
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
    fn resolves_themed_docs_svg_pairs() {
        assert_eq!(
            themed_docs_svg_variants("/assets/docs/module-camera.svg"),
            Some((
                "/assets/docs/module-camera-dark.svg".into(),
                "/assets/docs/module-camera-light.svg".into(),
            ))
        );
        assert_eq!(
            themed_docs_svg_variants("https://nativeview.org/assets/docs/module-gauge.svg"),
            Some((
                "https://nativeview.org/assets/docs/module-gauge-dark.svg".into(),
                "https://nativeview.org/assets/docs/module-gauge-light.svg".into(),
            ))
        );
        assert_eq!(themed_docs_svg_variants("/assets/docs/logo.svg"), None);
        assert_eq!(themed_docs_svg_variants("/assets/docs/hero-dark.svg"), None);
    }

    #[test]
    fn resolve_image_url_prefixes_root_relative_with_base_path() {
        assert_eq!(
            resolve_image_url("/nv", "/assets/docs/module-camera.svg"),
            "/nv/assets/docs/module-camera.svg"
        );
        assert_eq!(
            resolve_image_url("", "/assets/docs/module-camera.svg"),
            "/assets/docs/module-camera.svg"
        );
    }
}
