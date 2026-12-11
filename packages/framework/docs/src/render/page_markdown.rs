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
        let source = code
            .map(|c| (c, "rust"))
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
