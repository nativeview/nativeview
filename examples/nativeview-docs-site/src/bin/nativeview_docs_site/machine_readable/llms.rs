//! `/llms.txt` (llmstxt.org index of every page's Markdown twin) and `/llms-full.txt` (the whole
//! docs corpus as one Markdown file).

use super::{
    API_INDEX_JSON, DEMOS_JSON, DocsCorpus, KEY_SYMBOLS, LLMS_FULL_TXT, MODULES_JSON,
    PROJECT_NAME, escape_link_label, plain,
};
use crate::document::canonical_url_for;

/// `llms.txt`: title, summary, machine-readable files, then pages grouped as `Docs`,
/// `Modules: <category>`, and `API Reference`.
pub(super) fn llms_txt(c: &DocsCorpus<'_>) -> String {
    let links = &c.links;
    let mut md = format!("# {PROJECT_NAME}\n\n> {}\n\n", c.summary());
    md.push_str(
        "Every docs and module page below links to its Markdown version (the HTML pages, with live \
         demos, are at the same URL without the `.md` suffix). API reference links point to HTML \
         reference pages.\n\n",
    );

    md.push_str("## Machine-readable files\n\n");
    md.push_str(&format!(
        "- [Full documentation]({}): every docs and module page in one Markdown file\n",
        links.file_url(LLMS_FULL_TXT)
    ));
    md.push_str(&format!(
        "- [Module catalog]({}): JSON list of modules with crate, category, guides, and public API symbols\n",
        links.route_file_url(MODULES_JSON.0, MODULES_JSON.1)
    ));
    md.push_str(&format!(
        "- [Demo catalog]({}): JSON list of interactive demos with routes, categories, primitives, and Rust source URLs\n",
        links.file_url(DEMOS_JSON)
    ));
    if c.api.is_some() {
        md.push_str(&format!(
            "- [API index]({}): JSON list of public Rust items with signatures and reference URLs\n",
            links.route_file_url(API_INDEX_JSON.0, API_INDEX_JSON.1)
        ));
    }

    md.push_str("\n## Docs\n\n");
    for page in c.pages.iter().filter(|p| c.module_of(&p.route).is_none()) {
        md.push_str(&c.page_list_entry(&page.title, page));
        md.push('\n');
    }

    for (cat_idx, category) in c.catalog.categories.iter().enumerate() {
        md.push_str(&format!("\n## Modules: {}\n\n", plain(category)));
        for module in c.catalog.modules.iter().filter(|m| m.category == cat_idx) {
            if let Some(page) = c.module_page(module) {
                md.push_str(&c.page_list_entry(&format!("{} (`{}`)", module.title, module.crate_name), page));
                md.push('\n');
            }
            for guide in c.guides(module) {
                md.push_str(&c.page_list_entry(&format!("{}: {}", module.title, guide.title), guide));
                md.push('\n');
            }
        }
    }

    md.push_str("\n## Demos\n\n");
    md.push_str(&format!(
        "- [Interactive demos]({}): Filterable catalog of interactive Rust UI demos\n",
        canonical_url_for(links.root, "/demos")
    ));
    for spec in nativeview_demos::DEMOS {
        let route_url = canonical_url_for(links.root, spec.route);
        let source_url = links.file_url(&format!("demos/{}.rs", spec.slug));
        md.push_str(&format!(
            "- [{}]({}) ([source]({})): {}\n",
            escape_link_label(spec.title),
            route_url,
            source_url,
            plain(spec.tagline),
        ));
    }

    if let Some(api) = c.api {
        md.push_str(&format!(
            "\n## API Reference\n\n- [API reference]({}): Rust API reference for every crate\n",
            links.html_url("/api")
        ));
        for krate in &api.crates {
            let summary = plain(&krate.summary);
            let sep = if summary.is_empty() { "" } else { ": " };
            md.push_str(&format!(
                "- [{}]({}){sep}{summary}\n",
                krate.name,
                links.html_url(&krate.route())
            ));
        }
    }
    md
}

/// `llms-full.txt`: every page's Markdown (each opens with `# <Title>` and `URL: <canonical>`),
/// then each crate's `//!` summary and key public signatures.
pub(super) fn llms_full_txt(c: &DocsCorpus<'_>) -> String {
    let mut md = format!(
        "# {PROJECT_NAME}\n\n> {}\n\nComplete documentation of {PROJECT_NAME} in one file: {} pages. \
         Each page starts with a level-1 heading and its canonical URL. Index: {}\n",
        c.summary(),
        c.pages.len(),
        c.links.file_url(super::LLMS_TXT)
    );
    for page in &c.pages {
        md.push_str("\n---\n\n");
        md.push_str(&c.page_markdown(page));
    }
    md.push_str(&format!(
        "\n---\n\n# Interactive Demos\n\nURL: {}\n\n",
        canonical_url_for(c.links.root, "/demos")
    ));
    for spec in nativeview_demos::DEMOS {
        let route_url = canonical_url_for(c.links.root, spec.route);
        let source_url = c.links.file_url(&format!("demos/{}.rs", spec.slug));
        md.push_str(&format!(
            "- [{}]({}) ([source]({})): {}\n",
            escape_link_label(spec.title),
            route_url,
            source_url,
            plain(spec.tagline),
        ));
    }
    let Some(api) = c.api else {
        return md;
    };
    md.push_str(&format!(
        "\n---\n\n# API Reference\n\nURL: {}\n\nRust crates with their `//!` summary and key public items. \
         Module crates list more items on their module page above.\n",
        c.links.html_url("/api")
    ));
    for krate in &api.crates {
        if let Some(section) = c.api_section(&krate.name, "##", KEY_SYMBOLS) {
            md.push('\n');
            md.push_str(&section);
            md.push('\n');
        }
    }
    md
}
