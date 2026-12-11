//! The docs page as standalone Markdown for the article's Copy .md action, through the same
//! serializer as the static site's `<route>.md` twins ([`nativeview_mdx::to_markdown`]).

use nativeview_mdx::to_markdown::{fenced, plain, render_page, RenderContext};
use nativeview_mdx::CompiledPage;

use crate::config::DocsSiteConfig;
use crate::registry::PlaygroundRegistry;

struct DocsLinks<'a> {
    config: &'a DocsSiteConfig,
    playgrounds: &'a PlaygroundRegistry,
}

impl RenderContext for DocsLinks<'_> {
    fn link(&self, url: &str) -> String {
        self.config.resolve_docs_href(url)
    }

    fn asset(&self, url: &str) -> String {
        if url.starts_with('/') && !url.starts_with("//") {
            self.config.resolve_href(url)
        } else {
            url.to_owned()
        }
    }

    fn demo(&self, id: &str, title: Option<&str>, code: Option<&str>) -> String {
        let meta = self.playgrounds.get(id).map(|entry| &entry.meta);
        let title = title.or(meta.map(|m| m.title.as_str())).unwrap_or(id);
        let mut md = format!("**Live demo: {}**", plain(title));
        // An empty `code=""` prop falls back to the registered demo source.
        let source = code
            .map(|c| (c, "rust"))
            .filter(|(c, _)| !c.trim().is_empty())
            .or_else(|| meta.map(|m| (m.source_code.as_str(), m.language.as_str())))
            .filter(|(c, _)| !c.trim().is_empty());
        if let Some((source, lang)) = source {
            md.push_str("\n\n");
            md.push_str(&fenced(lang, source));
        }
        md
    }

    fn bento(&self, _id: &str) -> String {
        String::new()
    }
}

/// `page` as Markdown: `# title`, description quote, then the body with links resolved to this
/// site's hrefs and live demos replaced by their title and source.
pub fn page_markdown(page: &CompiledPage, config: &DocsSiteConfig, playgrounds: &PlaygroundRegistry) -> String {
    render_page(page, None, &DocsLinks { config, playgrounds })
}

#[cfg(test)]
mod tests {
    use nativeview_view::Node;

    use super::*;
    use crate::registry::PlaygroundMeta;

    fn demo_md(code: Option<&str>) -> String {
        let config = DocsSiteConfig::new("Docs");
        let mut playgrounds = PlaygroundRegistry::new();
        playgrounds.register(PlaygroundMeta::new("counter", "Counter", "let n = 1;"), Node::new);
        DocsLinks { config: &config, playgrounds: &playgrounds }.demo("counter", None, code)
    }

    #[test]
    fn empty_or_blank_code_prop_falls_back_to_the_registered_source() {
        for code in [None, Some(""), Some("  \n")] {
            let md = demo_md(code);
            assert!(md.starts_with("**Live demo: Counter**"), "{md}");
            assert!(md.contains("let n = 1;"), "{code:?}: {md}");
        }
        let md = demo_md(Some("fn inline() {}"));
        assert!(md.contains("```rust\nfn inline() {}") && !md.contains("let n = 1;"), "{md}");
    }
}
