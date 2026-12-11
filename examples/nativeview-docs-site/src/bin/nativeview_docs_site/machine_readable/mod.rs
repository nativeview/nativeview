//! Machine-readable docs outputs for AI agents and crawlers, generated from the same
//! [`CompiledSite`] and `api.nv-api` index as the HTML pages:
//!
//! - `<route>.md` per docs/module page (clean Markdown, no MDX component tags), advertised from the
//!   HTML page via `<link rel="alternate" type="text/markdown">`.
//! - `/llms.txt` (llmstxt.org index) and `/llms-full.txt` (whole corpus in one file).
//! - `/docs/modules.json` (module catalog) and `/docs/api/index.json` (public Rust items).

mod catalog_json;
mod llms;
mod markdown;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_docs::{DocsSiteConfig, PlaygroundRegistry};
use nativeview_docs_site::bento::overview::{ModuleCatalog, ModuleEntry};
use nativeview_mdx::{ApiCrate, ApiIndex, ApiItem, Block, CompiledPage, CompiledSite, NavNode};

use crate::document::{canonical_url_for, escape_xml};
use markdown::{RenderContext, code_span, escape_link_label, escape_text, fenced, render_blocks};

/// Name used as the `llms.txt` / `llms-full.txt` title.
pub(crate) const PROJECT_NAME: &str = "Native View Engine";
/// Public items listed per crate in `llms-full.txt` and `modules.json` `top_symbols`.
const KEY_SYMBOLS: usize = 12;
/// Public items listed in a module overview page's API section.
const MODULE_PAGE_SYMBOLS: usize = 60;

/// `<out>`-relative output files written by [`emit_machine_readable`].
pub(crate) const LLMS_TXT: &str = "llms.txt";
pub(crate) const LLMS_FULL_TXT: &str = "llms-full.txt";
/// Docs content routes and suffixes of the JSON catalogs (`/docs/modules.json`,
/// `/docs/api/index.json`).
const MODULES_JSON: (&str, &str) = ("/modules", ".json");
const API_INDEX_JSON: (&str, &str) = ("/api", "/index.json");

/// URL of a page's Markdown twin: `{site_root}{public_route}.md` (`/docs/modules` →
/// `/docs/modules.md`).
pub(crate) fn markdown_url(site_root: &str, public_route: &str) -> String {
    let trimmed = public_route.trim().trim_end_matches('/');
    let stem = if trimmed.is_empty() { "/index" } else { trimmed };
    format!("{site_root}{stem}.md")
}

/// `<head>` tag advertising the Markdown twin of an HTML docs page.
pub(crate) fn markdown_alternate_link(site_root: &str, public_route: &str, title: &str) -> String {
    format!(
        "<link rel=\"alternate\" type=\"text/markdown\" href=\"{}\" title=\"{} (Markdown)\">",
        escape_xml(&markdown_url(site_root, public_route)),
        escape_xml(title)
    )
}

/// OpenGraph PNG of a module bento (emitted by `bento_export` into `assets/docs/bento/`).
pub(crate) fn bento_og_url(site_root: &str, bento_id: &str) -> String {
    format!("{site_root}/assets/docs/bento/{bento_id}-og.png")
}

/// `text` on one line with whitespace runs collapsed (JSON fields, signatures).
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`one_line`] escaped for Markdown prose.
fn plain(text: &str) -> String {
    escape_text(&one_line(text))
}

/// Absolute URLs of docs content routes (`/modules/camera`) for one build.
pub(crate) struct SiteLinks<'a> {
    site: &'a CompiledSite,
    cfg: &'a DocsSiteConfig,
    /// `site_url` + `base_path`, without trailing slash.
    root: &'a str,
}

impl<'a> SiteLinks<'a> {
    pub(crate) fn new(site: &'a CompiledSite, cfg: &'a DocsSiteConfig, root: &'a str) -> Self {
        Self { site, cfg, root }
    }

    fn public(&self, content_route: &str) -> String {
        self.cfg.docs_route_for_content(content_route).as_str().to_owned()
    }

    fn html_url(&self, content_route: &str) -> String {
        canonical_url_for(self.root, &self.public(content_route))
    }

    fn md_url(&self, content_route: &str) -> String {
        markdown_url(self.root, &self.public(content_route))
    }

    /// File next to a docs route (`/modules` + `.json` → `{root}/docs/modules.json`).
    fn route_file_url(&self, content_route: &str, suffix: &str) -> String {
        format!("{}{}{suffix}", self.root, self.public(content_route).trim_end_matches('/'))
    }

    /// Site file outside the docs prefix (`/llms.txt`).
    fn file_url(&self, path: &str) -> String {
        format!("{}/{}", self.root, path.trim_start_matches('/'))
    }

    /// In-page link target → absolute URL: docs pages (whether written as content routes like
    /// `/modules/camera` or public routes like `/docs/modules/camera`) point at their `.md` twin;
    /// custom/site routes (like `/examples`) point at their canonical HTML URL without prepending
    /// `docs_prefix`; anchors, external, and relative links stay unchanged.
    fn resolve(&self, url: &str) -> String {
        let url = url.trim();
        if !url.starts_with('/') || url.starts_with("//") {
            return url.to_owned();
        }
        let (path, anchor) = url.split_once('#').map_or((url, None), |(p, a)| (p, Some(a)));
        let base = if self.site.page(path).is_some() {
            self.md_url(path)
        } else if let Some(content) = self.cfg.content_route_for(path)
            && self.site.page(&content).is_some()
        {
            self.md_url(&content)
        } else {
            canonical_url_for(self.root, path)
        };
        match anchor {
            Some(a) if !a.is_empty() => format!("{base}#{a}"),
            _ => base,
        }
    }
}

/// Everything the machine-readable outputs are derived from, in sidebar order.
pub(crate) struct DocsCorpus<'a> {
    links: SiteLinks<'a>,
    api: Option<&'a ApiIndex>,
    catalog: ModuleCatalog,
    playgrounds: Arc<PlaygroundRegistry>,
    pages: Vec<&'a CompiledPage>,
}

impl<'a> DocsCorpus<'a> {
    pub(crate) fn new(
        site: &'a CompiledSite,
        cfg: &'a DocsSiteConfig,
        site_root: &'a str,
        api: Option<&'a ApiIndex>,
    ) -> Self {
        Self {
            links: SiteLinks::new(site, cfg, site_root),
            api,
            catalog: ModuleCatalog::from_site(site),
            playgrounds: nativeview_docs_site::playground_registry(),
            pages: nav_ordered_pages(site),
        }
    }

    /// One-sentence project summary: the docs root page's frontmatter description.
    fn summary(&self) -> String {
        self.links
            .site
            .page("/")
            .map(|p| plain(&p.description))
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| String::from("Cross-platform UI engine written in Rust."))
    }

    /// Module whose overview (`/modules/<slug>`) or guide (`/modules/<slug>/…`) is `route`.
    fn module_of(&self, route: &str) -> Option<&ModuleEntry> {
        self.catalog.modules.iter().find(|m| {
            let base = m.content_route();
            route == base || route.strip_prefix(&base).is_some_and(|r| r.starts_with('/'))
        })
    }

    /// Guide pages under a module, sidebar order.
    fn guides(&self, module: &ModuleEntry) -> impl Iterator<Item = &'a CompiledPage> + '_ {
        let base = module.content_route();
        self.pages.iter().copied().filter(move |p| {
            p.route.strip_prefix(&base).is_some_and(|r| r.starts_with('/'))
        })
    }

    fn module_page(&self, module: &ModuleEntry) -> Option<&'a CompiledPage> {
        let route = module.content_route();
        self.pages.iter().copied().find(|p| p.route == route)
    }

    /// Public items of `crate_name` (crate-root re-exports first) with the crate itself.
    fn crate_api(&self, crate_name: &str) -> Option<(&'a ApiCrate, Vec<&'a ApiItem>)> {
        let api = self.api?;
        let (idx, krate) = api.crate_by_name(crate_name)?;
        let mut items: Vec<&ApiItem> = api.items_for_crate(idx).collect();
        items.sort_by_key(|item| !item.module_path.is_empty());
        Some((krate, items))
    }

    fn item_url(&self, krate: &ApiCrate, item: &ApiItem) -> String {
        self.links.html_url(&item.route(&krate.name))
    }

    /// `## API reference` section of a crate: `//!` summary, reference link, and up to `limit`
    /// public signatures.
    fn api_section(&self, crate_name: &str, heading: &str, limit: usize) -> Option<String> {
        let (krate, items) = self.crate_api(crate_name)?;
        let mut md = format!("{heading} API reference: `{}`\n\n", krate.name);
        let summary = plain(&krate.summary);
        if !summary.is_empty() {
            md.push_str(&format!("{summary}\n\n"));
        }
        md.push_str(&format!(
            "Full reference ({} public items): {}\n\n",
            items.len(),
            self.links.html_url(&krate.route())
        ));
        for item in items.iter().take(limit) {
            let sig = one_line(&item.signature);
            let sig = if sig.is_empty() { item.display_path(&krate.lib_name) } else { sig };
            let summary = plain(&item.summary);
            let sep = if summary.is_empty() { "" } else { ": " };
            md.push_str(&format!(
                "- [{}]({}){sep}{summary}\n",
                code_span(&sig),
                self.item_url(krate, item)
            ));
        }
        if items.len() > limit {
            md.push_str(&format!("- {} more items in the full reference\n", items.len() - limit));
        }
        Some(md.trim_end().to_owned())
    }

    /// Module directory grouped by category (replaces `<ModuleBento id="modules-directory">`).
    fn module_directory(&self) -> String {
        let mut md = String::new();
        for (cat_idx, category) in self.catalog.categories.iter().enumerate() {
            md.push_str(&format!("### {}\n\n", plain(category)));
            for module in self.catalog.modules.iter().filter(|m| m.category == cat_idx) {
                let desc = plain(&module.description);
                let sep = if desc.is_empty() { "" } else { ": " };
                md.push_str(&format!(
                    "- [{}]({}) ({}){sep}{desc}\n",
                    escape_link_label(&plain(&module.title)),
                    self.links.md_url(&module.content_route()),
                    code_span(&module.crate_name),
                ));
            }
            md.push('\n');
        }
        md.trim_end().to_owned()
    }

    /// Self-contained Markdown of one page: title, canonical URL, description, body, and for
    /// module overview pages the guide list and crate API section.
    pub(crate) fn page_markdown(&self, page: &CompiledPage) -> String {
        let html_url = self.links.html_url(&page.route);
        let mut md = format!("# {}\n\nURL: {html_url}\n", plain(&page.title));
        let description = plain(&page.description);
        if !description.is_empty() {
            md.push_str(&format!("\n> {description}\n"));
        }
        // The frontmatter title replaces the body's own leading H1.
        let body_blocks = match page.blocks.first() {
            Some(Block::Heading { level: 1, .. }) => &page.blocks[1..],
            _ => &page.blocks[..],
        };
        let ctx = PageContext { corpus: self, page_url: &html_url };
        let body = render_blocks(body_blocks, &ctx);
        if !body.is_empty() {
            md.push('\n');
            md.push_str(&body);
            md.push('\n');
        }
        if let Some(module) = self.module_of(&page.route).filter(|m| m.content_route() == page.route) {
            // The sidebar lists guides in HTML; list those the body does not link already.
            let (linked, unlinked): (Vec<_>, Vec<_>) = self
                .guides(module)
                .partition(|g| body.contains(&format!("({}", self.links.md_url(&g.route))));
            if !unlinked.is_empty() {
                let heading = if linked.is_empty() { "Guides" } else { "More guides" };
                let entries: Vec<String> =
                    unlinked.iter().map(|g| self.page_list_entry(&g.title, g)).collect();
                md.push_str(&format!("\n## {heading}\n\n{}\n", entries.join("\n")));
            }
            if let Some(api) = self.api_section(&module.crate_name, "##", MODULE_PAGE_SYMBOLS) {
                md.push_str(&format!("\n{api}\n"));
            }
        }
        md
    }

    /// `- [title](md_url): description` line of an llms.txt / guide list.
    fn page_list_entry(&self, title: &str, page: &CompiledPage) -> String {
        let description = plain(&page.description);
        let sep = if description.is_empty() { "" } else { ": " };
        format!(
            "- [{}]({}){sep}{description}",
            escape_link_label(&plain(title)),
            self.links.md_url(&page.route)
        )
    }
}

struct PageContext<'c, 'a> {
    corpus: &'c DocsCorpus<'a>,
    page_url: &'c str,
}

impl RenderContext for PageContext<'_, '_> {
    fn link(&self, url: &str) -> String {
        self.corpus.links.resolve(url)
    }

    fn asset(&self, url: &str) -> String {
        if url.starts_with('/') && !url.starts_with("//") {
            self.corpus.links.file_url(url)
        } else {
            url.to_owned()
        }
    }

    fn demo(&self, id: &str, title: Option<&str>, code: Option<&str>) -> String {
        let meta = self.corpus.playgrounds.get(id).map(|entry| &entry.meta);
        let title = title.or(meta.map(|m| m.title.as_str())).unwrap_or(id);
        let mut md = format!("**Live demo: {}**", plain(title));
        if let Some(desc) = meta
            .and_then(|m| m.description.as_deref())
            .map(plain)
            .filter(|d| !d.is_empty())
        {
            md.push_str(&format!(" ({})", desc.trim_end_matches('.')));
        }
        md.push_str(&format!(". Runs in the browser on [the HTML page]({}).", self.page_url));
        let source = code
            .filter(|c| !c.trim().is_empty())
            .map(|c| (c, "rust"))
            .or_else(|| {
                meta.map(|m| (m.source_code.as_str(), m.language.as_str()))
                    .filter(|(c, _)| !c.trim().is_empty())
            });
        if let Some((source, lang)) = source {
            md.push_str("\n\n");
            md.push_str(&fenced(lang, source));
        }
        md
    }

    fn bento(&self, id: &str) -> String {
        if id == nativeview_docs_site::bento::overview::DIRECTORY_BENTO_ID {
            self.corpus.module_directory()
        } else {
            String::new()
        }
    }
}

/// Pages in sidebar order (folder index page before its children), then any page the sidebar
/// omits, in compile order.
fn nav_ordered_pages(site: &CompiledSite) -> Vec<&CompiledPage> {
    fn collect(nodes: &[NavNode], routes: &mut Vec<String>) {
        for node in nodes {
            match node {
                NavNode::Page { route, .. } => routes.push(route.clone()),
                NavNode::Folder { index_route, children, .. } => {
                    routes.extend(index_route.iter().cloned());
                    collect(children, routes);
                }
                NavNode::Separator { .. } | NavNode::ExternalLink { .. } => {}
            }
        }
    }
    let mut routes = Vec::new();
    collect(&site.nav.items, &mut routes);
    let mut seen = BTreeSet::new();
    let mut pages = Vec::with_capacity(site.pages.len());
    for page in routes.iter().filter_map(|r| site.page(r)).chain(site.pages.iter()) {
        if seen.insert(page.route.as_str()) {
            pages.push(page);
        }
    }
    pages
}

/// Counts reported by [`emit_machine_readable`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct MachineReadableSummary {
    pub markdown_pages: usize,
    pub llms_full_bytes: usize,
    pub modules: usize,
}

fn write_file(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

/// `<out>`-relative file of a public route plus `suffix` (`/docs/modules` + `.md`).
///
/// Mirrors [`markdown_url`] on root `"/"` (`index.md`) and strips leading `'/'` when `stem` is
/// empty so `out.join(...)` never discards `out`.
fn out_path(out: &Path, public_route: &str, suffix: &str) -> PathBuf {
    let stem = public_route.trim().trim_matches('/');
    if stem.is_empty() {
        if suffix == ".md" {
            out.join("index.md")
        } else {
            out.join(suffix.trim_start_matches('/'))
        }
    } else {
        out.join(format!("{stem}{suffix}"))
    }
}

/// Writes every `<route>.md`, `llms.txt`, `llms-full.txt`, `docs/modules.json`, and (with an API
/// index) `docs/api/index.json` into `out`.
pub(crate) fn emit_machine_readable(out: &Path, corpus: &DocsCorpus<'_>) -> Result<MachineReadableSummary, String> {
    for page in &corpus.pages {
        let public = corpus.links.public(&page.route);
        write_file(&out_path(out, &public, ".md"), &corpus.page_markdown(page))?;
    }
    write_file(&out.join(LLMS_TXT), &llms::llms_txt(corpus))?;
    let full = llms::llms_full_txt(corpus);
    write_file(&out.join(LLMS_FULL_TXT), &full)?;
    let (route, suffix) = MODULES_JSON;
    write_file(&out_path(out, &corpus.links.public(route), suffix), &catalog_json::modules_json(corpus)?)?;
    if let Some(api) = corpus.api {
        let (route, suffix) = API_INDEX_JSON;
        write_file(
            &out_path(out, &corpus.links.public(route), suffix),
            &catalog_json::api_index_json(corpus, api)?,
        )?;
    }
    Ok(MachineReadableSummary {
        markdown_pages: corpus.pages.len(),
        llms_full_bytes: full.len(),
        modules: corpus.catalog.modules.len(),
    })
}
