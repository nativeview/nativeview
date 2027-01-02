//! Reusable `llms.txt`, `llms-full.txt`, and per-page `.md` generation built directly over
//! [`nativeview_mdx::to_markdown`] and [`DocsSiteConfig`].
//!
//! Any documentation site embedded with `nativeview-docs` can generate standards-compliant
//! `llms.txt` indexes, complete single-file `llms-full.txt` bundles, and clean per-route `.md`
//! twins without duplicating Markdown AST serialization logic.

use nativeview_abi::codec::html_entity::xml_escaped;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_mdx::to_markdown::{
    RenderContext, code_span, escape_link_label, fenced, one_line, plain, render_page,
};
use nativeview_mdx::{ApiIndex, CompiledPage, CompiledSite, NavNode};

use crate::config::DocsSiteConfig;
use crate::registry::{PlaygroundMeta, PlaygroundRegistry};

/// Standard filename for the llmstxt.org site index.
pub const LLMS_TXT: &str = "llms.txt";
/// Standard filename for the complete single-file Markdown corpus.
pub const LLMS_FULL_TXT: &str = "llms-full.txt";

/// Extra link listed inside [`LlmsOptions::machine_readable_files`] or [`LlmsExtraSection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmsExtraLink {
    /// Human-readable link title.
    pub title: String,
    /// Absolute URL for the linked resource.
    pub url: String,
    /// Short one-line description shown after the link.
    pub description: String,
}

impl LlmsExtraLink {
    /// Creates a new link entry for `llms.txt`.
    pub fn new(
        title: impl Into<String>,
        url: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            url: url.into(),
            description: description.into(),
        }
    }
}

/// Additional section appended to `llms.txt` (e.g. interactive demos, JSON catalogs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmsExtraSection {
    /// Level-2 Markdown section heading (without leading `## `).
    pub heading: String,
    /// Optional introductory paragraph printed before the links.
    pub intro: Option<String>,
    /// Bullet links emitted inside this section.
    pub links: Vec<LlmsExtraLink>,
}

/// Callback appending custom Markdown sections to a page's `.md` twin.
pub type PageAppendixFn<'a> = &'a dyn Fn(&CompiledPage) -> Option<String>;

/// Optional hooks and metadata configuring [`LlmsBundle::generate`].
pub struct LlmsOptions<'a> {
    /// Deployed site origin + base path without trailing slash (e.g. `"https://docs.example.org"`).
    /// When empty, defaults to `config.site_url` + `config.base_path`.
    pub site_root: Option<&'a str>,
    /// Optional one-line project summary overriding the root page's frontmatter description.
    pub summary: Option<&'a str>,
    /// Optional registered playgrounds used to inline live demo titles & Rust source code.
    pub playgrounds: Option<&'a PlaygroundRegistry>,
    /// Optional API index included under an `## API Reference` section.
    pub api_index: Option<&'a ApiIndex>,
    /// Extra links included under `## Machine-readable files` alongside `llms-full.txt`.
    pub machine_readable_files: Vec<LlmsExtraLink>,
    /// Extra sections appended after `## Docs` in `llms.txt`.
    pub extra_sections: Vec<LlmsExtraSection>,
    /// Optional renderer replacing `<ModuleBento id="..." />` embeds.
    pub bento_renderer: Option<&'a dyn Fn(&str) -> String>,
    /// Optional per-page Markdown appendix appended to each page's `.md` twin.
    pub page_appendix: Option<PageAppendixFn<'a>>,
    /// Maximum public API items listed per crate in `llms-full.txt` (default `12`).
    pub api_key_symbols: usize,
}

impl Default for LlmsOptions<'_> {
    fn default() -> Self {
        Self {
            site_root: None,
            summary: None,
            playgrounds: None,
            api_index: None,
            machine_readable_files: Vec::new(),
            extra_sections: Vec::new(),
            bento_renderer: None,
            page_appendix: None,
            api_key_symbols: 12,
        }
    }
}

/// Generated `llms.txt`, `llms-full.txt`, and per-page `(public_route, markdown)` twins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmsBundle {
    /// Contents of `llms.txt`.
    pub llms_txt: String,
    /// Contents of `llms-full.txt`.
    pub llms_full_txt: String,
    /// Per-page `(public_route, markdown)` pairs in navigation order.
    pub pages: Vec<(String, String)>,
}

/// File counts returned by [`LlmsBundle::write_to`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlmsEmitSummary {
    /// Number of per-page `.md` twins written.
    pub markdown_pages: usize,
    /// Byte length of `llms.txt`.
    pub llms_txt_bytes: usize,
    /// Byte length of `llms-full.txt`.
    pub llms_full_bytes: usize,
}

/// Canonical HTML URL of `public_route` under `site_root` (always trailing-slash terminated).
#[must_use]
pub fn canonical_html_url(site_root: &str, public_route: &str) -> String {
    let root = site_root.trim().trim_end_matches('/');
    let trimmed = public_route.trim().trim_matches('/');
    if trimmed.is_empty() {
        format!("{root}/")
    } else {
        format!("{root}/{trimmed}/")
    }
}

/// URL of a page's Markdown twin: `{site_root}{public_route}.md` (`"/"` -> `"{site_root}/index.md"`).
#[must_use]
pub fn markdown_url_for(site_root: &str, public_route: &str) -> String {
    let root = site_root.trim().trim_end_matches('/');
    let trimmed = public_route.trim().trim_end_matches('/');
    let stem = if trimmed.is_empty() { "/index" } else { trimmed };
    format!("{root}{stem}.md")
}

/// `<head>` `<link rel="alternate" type="text/markdown">` tag advertising a page's `.md` twin.
#[must_use]
pub fn markdown_alternate_link_tag(site_root: &str, public_route: &str, title: &str) -> String {
    format!(
        "<link rel=\"alternate\" type=\"text/markdown\" href=\"{}\" title=\"{} (Markdown)\">",
        xml_escaped(&markdown_url_for(site_root, public_route)),
        xml_escaped(title),
    )
}

/// Output path relative to `out` for `public_route` + `suffix` (`"/"` + `".md"` -> `out/index.md`).
///
/// Rejects path-traversal segments (`..`, `.`), backslashes, control characters, drive prefixes,
/// and suffixes escaping `out`.
pub fn out_path_for(out: &Path, public_route: &str, suffix: &str) -> Result<PathBuf, String> {
    if suffix.contains("..")
        || suffix.contains('\\')
        || suffix.bytes().any(|b| b.is_ascii_control())
    {
        return Err(format!("invalid output suffix '{suffix}'"));
    }
    let clean_suffix = suffix.trim_start_matches('/');
    let stem = public_route.trim().trim_matches('/');
    if stem.is_empty() {
        let leaf = if suffix == ".md" { "index.md" } else { clean_suffix };
        if leaf.is_empty() || leaf.contains("..") || leaf.contains('\\') {
            return Err(format!("invalid root output path for suffix '{suffix}'"));
        }
        return Ok(out.join(leaf));
    }
    let mut rel = PathBuf::new();
    let segments: Vec<&str> = stem.split('/').collect();
    for (idx, seg) in segments.iter().enumerate() {
        if seg.is_empty()
            || *seg == "."
            || *seg == ".."
            || seg.contains('\\')
            || seg.contains(':')
            || seg.bytes().any(|b| b.is_ascii_control())
        {
            return Err(format!("unsafe route segment '{seg}' in '{public_route}'"));
        }
        if idx + 1 == segments.len() {
            if suffix.starts_with('/') {
                rel.push(seg);
                for sub in clean_suffix.split('/').filter(|s| !s.is_empty()) {
                    if sub == "." || sub == ".." || sub.contains(':') {
                        return Err(format!("unsafe suffix segment '{sub}' in '{suffix}'"));
                    }
                    rel.push(sub);
                }
            } else {
                rel.push(format!("{seg}{suffix}"));
            }
        } else {
            rel.push(seg);
        }
    }
    Ok(out.join(rel))
}

/// Returns every page of `site` in sidebar navigation order (folder index pages before their
/// children), followed by any pages omitted from the sidebar in compile order.
#[must_use]
pub fn nav_ordered_pages(site: &CompiledSite) -> Vec<&CompiledPage> {
    fn collect(nodes: &[NavNode], routes: &mut Vec<String>) {
        for node in nodes {
            match node {
                NavNode::Page { route, .. } => routes.push(route.clone()),
                NavNode::Folder {
                    index_route,
                    children,
                    ..
                } => {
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

fn resolve_site_root(config: &DocsSiteConfig, explicit: Option<&str>) -> String {
    if let Some(root) = explicit {
        return root.trim().trim_end_matches('/').to_owned();
    }
    let origin = config.site_url.as_deref().unwrap_or("").trim().trim_end_matches('/');
    let base = config.base_path.trim().trim_end_matches('/');
    format!("{origin}{base}")
}

struct LlmsPageContext<'a> {
    site: &'a CompiledSite,
    config: &'a DocsSiteConfig,
    site_root: &'a str,
    page_url: &'a str,
    playgrounds: Option<&'a PlaygroundRegistry>,
    bento_renderer: Option<&'a dyn Fn(&str) -> String>,
}

impl RenderContext for LlmsPageContext<'_> {
    fn link(&self, url: &str) -> String {
        let trimmed = url.trim();
        if !trimmed.starts_with('/') || trimmed.starts_with("//") {
            return trimmed.to_owned();
        }
        let (path, anchor) = trimmed.split_once('#').map_or((trimmed, None), |(p, a)| (p, Some(a)));
        let base = if self.site.page(path).is_some() {
            let public = self.config.docs_route_for_content(path);
            markdown_url_for(self.site_root, public.as_str())
        } else if let Some(content) = self.config.content_route_for(path)
            && self.site.page(&content).is_some()
        {
            let public = self.config.docs_route_for_content(&content);
            markdown_url_for(self.site_root, public.as_str())
        } else {
            canonical_html_url(self.site_root, path)
        };
        match anchor {
            Some(a) if !a.is_empty() => format!("{base}#{a}"),
            _ => base,
        }
    }

    fn asset(&self, url: &str) -> String {
        if url.starts_with('/') && !url.starts_with("//") {
            format!("{}/{}", self.site_root, url.trim_start_matches('/'))
        } else {
            url.to_owned()
        }
    }

    fn demo(&self, id: &str, title: Option<&str>, code: Option<&str>) -> String {
        let meta = self.playgrounds.and_then(|pg| pg.get(id)).map(|e| &e.meta);
        demo_markdown(id, title, code, meta, self.page_url)
    }

    fn bento(&self, id: &str) -> String {
        self.bento_renderer.map_or_else(String::new, |f| f(id))
    }
}

/// A live demo in Markdown: its title, what it shows, a link to the page that runs it and its
/// source (`code` if the page shows its own, else that of the playground).
#[must_use]
pub fn demo_markdown(
    id: &str,
    title: Option<&str>,
    code: Option<&str>,
    meta: Option<&PlaygroundMeta>,
    page_url: &str,
) -> String {
    let title = title.or(meta.map(|m| m.title.as_str())).unwrap_or(id);
    let mut md = format!("**Live demo: {}**", plain(title));
    if let Some(desc) = meta
        .and_then(|m| m.description.as_deref())
        .map(plain)
        .filter(|d| !d.is_empty())
    {
        md.push_str(&format!(" ({})", desc.trim_end_matches('.')));
    }
    md.push_str(&format!(". Runs in the browser on [the HTML page]({page_url})."));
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

impl LlmsBundle {
    /// Generates `llms.txt`, `llms-full.txt`, and per-page `.md` twins for `site`.
    #[must_use]
    pub fn generate(site: &CompiledSite, config: &DocsSiteConfig, opts: &LlmsOptions<'_>) -> Self {
        let site_root = resolve_site_root(config, opts.site_root);
        let ordered = nav_ordered_pages(site);
        let summary = opts
            .summary
            .map(plain)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                site.page("/")
                    .map(|p| plain(&p.description))
                    .filter(|d| !d.is_empty())
            })
            .unwrap_or_else(|| plain(&config.site_tagline));

        let file_url = |rel: &str| {
            if site_root.is_empty() {
                format!("/{}", rel.trim_start_matches('/'))
            } else {
                format!("{site_root}/{}", rel.trim_start_matches('/'))
            }
        };

        // 1. Per-page `.md` twins
        let mut pages = Vec::with_capacity(ordered.len());
        for page in &ordered {
            let public = config.docs_route_for_content(&page.route);
            let html_url = canonical_html_url(&site_root, public.as_str());
            let ctx = LlmsPageContext {
                site,
                config,
                site_root: &site_root,
                page_url: &html_url,
                playgrounds: opts.playgrounds,
                bento_renderer: opts.bento_renderer,
            };
            let mut md = render_page(page, Some(&html_url), &ctx);
            if let Some(appendix_fn) = opts.page_appendix
                && let Some(extra) = appendix_fn(page)
                && !extra.trim().is_empty()
            {
                md.push('\n');
                md.push_str(extra.trim_end());
                md.push('\n');
            }
            pages.push((public.as_str().to_owned(), md));
        }

        // 2. `llms.txt`
        let mut index_md = format!("# {}\n\n", plain(&config.site_title));
        if !summary.is_empty() {
            index_md.push_str(&format!("> {summary}\n\n"));
        }
        index_md.push_str(
            "Every documentation page below links to its clean Markdown version (the HTML page is \
             at the same URL without the `.md` suffix).\n\n",
        );
        index_md.push_str("## Machine-readable files\n\n");
        index_md.push_str(&format!(
            "- [Full documentation]({}): every documentation page in one Markdown file\n",
            file_url(LLMS_FULL_TXT)
        ));
        for extra in &opts.machine_readable_files {
            append_link_line(&mut index_md, extra);
        }

        index_md.push_str("\n## Docs\n\n");
        for page in &ordered {
            let public = config.docs_route_for_content(&page.route);
            let url = markdown_url_for(&site_root, public.as_str());
            let desc = plain(&page.description);
            let sep = if desc.is_empty() { "" } else { ": " };
            index_md.push_str(&format!(
                "- [{}]({}){sep}{desc}\n",
                escape_link_label(&plain(&page.title)),
                url,
            ));
        }

        for section in &opts.extra_sections {
            index_md.push_str(&format!("\n## {}\n\n", plain(&section.heading)));
            if let Some(intro) = section.intro.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                index_md.push_str(intro);
                index_md.push_str("\n\n");
            }
            for link in &section.links {
                append_link_line(&mut index_md, link);
            }
        }

        if let Some(api) = opts.api_index
            && !api.crates.is_empty()
        {
            let api_root_pub = config.docs_route_for_content("/api");
            index_md.push_str(&format!(
                "\n## API Reference\n\n- [API reference]({}): Rust API reference for every crate\n",
                canonical_html_url(&site_root, api_root_pub.as_str()),
            ));
            for krate in &api.crates {
                let kpub = config.docs_route_for_content(&krate.route());
                let ksum = plain(&krate.summary);
                let sep = if ksum.is_empty() { "" } else { ": " };
                index_md.push_str(&format!(
                    "- [{}]({}){sep}{ksum}\n",
                    krate.name,
                    canonical_html_url(&site_root, kpub.as_str()),
                ));
            }
        }

        // 3. `llms-full.txt`
        let mut full_md = format!("# {}\n\n", plain(&config.site_title));
        if !summary.is_empty() {
            full_md.push_str(&format!("> {summary}\n\n"));
        }
        full_md.push_str(&format!(
            "Complete documentation of {} in one file: {} pages. Each page starts with a level-1 \
             heading and its canonical URL. Index: {}\n",
            plain(&config.site_title),
            pages.len(),
            file_url(LLMS_TXT),
        ));
        for (_, page_md) in &pages {
            full_md.push_str("\n---\n\n");
            full_md.push_str(page_md);
        }
        if let Some(api) = opts.api_index
            && !api.crates.is_empty()
        {
            let api_root_pub = config.docs_route_for_content("/api");
            full_md.push_str(&format!(
                "\n---\n\n# API Reference\n\nURL: {}\n",
                canonical_html_url(&site_root, api_root_pub.as_str()),
            ));
            for (idx, krate) in api.crates.iter().enumerate() {
                let kpub = config.docs_route_for_content(&krate.route());
                full_md.push_str(&format!("\n## API reference: `{}`\n\n", krate.name));
                let ksum = plain(&krate.summary);
                if !ksum.is_empty() {
                    full_md.push_str(&format!("{ksum}\n\n"));
                }
                let mut items: Vec<_> = api.items_for_crate(idx).collect();
                items.sort_by_key(|it| !it.module_path.is_empty());
                full_md.push_str(&format!(
                    "Full reference ({} public items): {}\n\n",
                    items.len(),
                    canonical_html_url(&site_root, kpub.as_str()),
                ));
                for item in items.iter().take(opts.api_key_symbols) {
                    let sig = one_line(&item.signature);
                    let sig = if sig.is_empty() {
                        item.display_path(&krate.lib_name)
                    } else {
                        sig
                    };
                    let item_pub = config.docs_route_for_content(&item.route(&krate.name));
                    let isum = plain(&item.summary);
                    let sep = if isum.is_empty() { "" } else { ": " };
                    full_md.push_str(&format!(
                        "- [{}]({}){sep}{isum}\n",
                        code_span(&sig),
                        canonical_html_url(&site_root, item_pub.as_str()),
                    ));
                }
            }
        }

        Self {
            llms_txt: index_md,
            llms_full_txt: full_md,
            pages,
        }
    }

    /// Writes `llms.txt`, `llms-full.txt`, and every `<route>.md` twin into `out_dir`.
    pub fn write_to(&self, out_dir: &Path) -> Result<LlmsEmitSummary, String> {
        for (public_route, md) in &self.pages {
            let path = out_path_for(out_dir, public_route, ".md")?;
            write_text_file(&path, md)?;
        }
        write_text_file(&out_dir.join(LLMS_TXT), &self.llms_txt)?;
        write_text_file(&out_dir.join(LLMS_FULL_TXT), &self.llms_full_txt)?;
        Ok(LlmsEmitSummary {
            markdown_pages: self.pages.len(),
            llms_txt_bytes: self.llms_txt.len(),
            llms_full_bytes: self.llms_full_txt.len(),
        })
    }
}

fn append_link_line(out: &mut String, link: &LlmsExtraLink) {
    let desc = plain(&link.description);
    let sep = if desc.is_empty() { "" } else { ": " };
    out.push_str(&format!(
        "- [{}]({}){sep}{desc}\n",
        escape_link_label(&plain(&link.title)),
        link.url,
    ));
}

/// Writes `contents` to `path` and makes its directories.
pub fn write_text_file(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use nativeview_mdx::{CompileOptions, SiteSource, compile_site};

    use super::*;

    #[test]
    fn generates_llms_txt_full_and_per_page_markdown_for_any_site() {
        let mut src = SiteSource::new();
        src.insert(
            "index.mdx",
            "---\ntitle: Welcome\ndescription: Acme SDK docs.\n---\n\n# Welcome\n\nSee [Auth](/guides/auth).\n",
        );
        src.insert(
            "guides/auth.mdx",
            "---\ntitle: Auth\ndescription: Token setup.\n---\n\n# Auth\n\n<Callout kind=\"tip\">Keep keys secret.</Callout>\n",
        );
        let site = compile_site(&src, &CompileOptions::default());
        let config = DocsSiteConfig::new("Acme Docs")
            .with_site_url("https://docs.acme.test")
            .with_docs_prefix("/docs");

        let bundle = LlmsBundle::generate(&site, &config, &LlmsOptions::default());
        assert!(bundle.llms_txt.contains("# Acme Docs"));
        assert!(bundle.llms_txt.contains("> Acme SDK docs."));
        assert!(bundle.llms_txt.contains("https://docs.acme.test/llms-full.txt"));
        assert!(bundle.llms_txt.contains("https://docs.acme.test/docs/guides/auth.md"));
        assert!(bundle.llms_full_txt.contains("# Auth"));
        assert!(bundle.llms_full_txt.contains("Keep keys secret."));
        assert_eq!(bundle.pages.len(), 2);
        let welcome = bundle.pages.iter().find(|(r, _)| r == "/docs").expect("welcome");
        assert!(welcome.1.contains("https://docs.acme.test/docs/guides/auth.md"));
        assert_eq!(
            markdown_alternate_link_tag("https://docs.acme.test", "/docs/guides/auth", "Auth"),
            "<link rel=\"alternate\" type=\"text/markdown\" href=\"https://docs.acme.test/docs/guides/auth.md\" title=\"Auth (Markdown)\">"
        );
    }
}
