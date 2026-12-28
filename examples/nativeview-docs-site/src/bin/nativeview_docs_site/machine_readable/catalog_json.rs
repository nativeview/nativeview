//! `/docs/modules.json` (module catalog) and `/docs/api/index.json` (public Rust items) with
//! deterministic key order (`serde_json::Map` is a `BTreeMap`) and sidebar / index item order.

use nativeview_mdx::{ApiCrate, ApiIndex, ApiItem};
use serde_json::{Value, json};

use super::{DocsCorpus, KEY_SYMBOLS, bento_og_url, one_line};
use crate::document::canonical_url_for;

/// Schema version of both JSON files; bump on incompatible field changes.
pub(super) const SCHEMA_VERSION: u32 = 1;

fn symbol_json(c: &DocsCorpus<'_>, krate: &ApiCrate, item: &ApiItem) -> Value {
    json!({
        "path": item.display_path(&krate.lib_name),
        "kind": item.kind.slug(),
        "signature": one_line(&item.signature),
        "summary": one_line(&item.summary),
        "url": c.item_url(krate, item),
    })
}

/// Catalog of every module in sidebar order.
pub(super) fn modules_json(c: &DocsCorpus<'_>) -> Result<String, String> {
    let links = &c.links;
    let modules: Vec<Value> = c
        .catalog
        .modules
        .iter()
        .map(|module| {
            let route = module.content_route();
            let guides: Vec<Value> = c
                .guides(module)
                .map(|g| {
                    json!({
                        "title": one_line(&g.title),
                        "description": one_line(&g.description),
                        "url": links.html_url(&g.route),
                        "markdown_url": links.md_url(&g.route),
                    })
                })
                .collect();
            let og_image = nativeview_docs_site::bento::find_module_bento(&module.slug)
                .map(|spec| bento_og_url(links.root, spec.id));
            let api = c.crate_api(&module.crate_name);
            json!({
                "slug": module.slug,
                "title": module.title,
                "crate_name": module.crate_name,
                "category": c.catalog.categories.get(module.category),
                "description": one_line(&module.description),
                "url": links.html_url(&route),
                "markdown_url": links.md_url(&route),
                "og_image": og_image,
                "guides": guides,
                "api_url": api.as_ref().map(|(krate, _)| links.html_url(&krate.route())),
                "api_summary": api.as_ref().map(|(krate, _)| one_line(&krate.summary)),
                "api_item_count": api.as_ref().map(|(_, items)| items.len()),
                "top_symbols": api.as_ref().map(|(krate, items)| {
                    items.iter().take(KEY_SYMBOLS).map(|item| symbol_json(c, krate, item)).collect::<Vec<_>>()
                }),
            })
        })
        .collect();
    let doc = json!({
        "schema_version": SCHEMA_VERSION,
        "name": super::PROJECT_NAME,
        "url": links.html_url("/modules"),
        "markdown_url": links.md_url("/modules"),
        "categories": c.catalog.categories,
        "modules": modules,
    });
    serde_json::to_string_pretty(&doc)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize modules.json: {e}"))
}

/// Every indexed crate and public item (without full rustdoc bodies; follow `url` for those).
pub(super) fn api_index_json(c: &DocsCorpus<'_>, api: &ApiIndex) -> Result<String, String> {
    let crates: Vec<Value> = api
        .crates
        .iter()
        .enumerate()
        .map(|(idx, krate)| {
            json!({
                "name": krate.name,
                "lib_name": krate.lib_name,
                "version": krate.version,
                "published": krate.published,
                "summary": one_line(&krate.summary),
                "url": c.links.html_url(&krate.route()),
                "item_count": api.items_for_crate(idx).count(),
            })
        })
        .collect();
    let items: Vec<Value> = api
        .items
        .iter()
        .filter_map(|item| {
            let krate = api.crates.get(usize::from(item.crate_idx))?;
            let mut v = symbol_json(c, krate, item);
            v["crate"] = json!(krate.name);
            Some(v)
        })
        .collect();
    let doc = json!({
        "schema_version": SCHEMA_VERSION,
        "name": super::PROJECT_NAME,
        "url": c.links.html_url("/api"),
        "crates": crates,
        "items": items,
    });
    serde_json::to_string(&doc)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize api index.json: {e}"))
}

/// Structured JSON array of every interactive demo in `nativeview_demos::DEMOS`.
pub(super) fn demos_json(c: &DocsCorpus<'_>) -> Result<String, String> {
    let links = &c.links;
    let demos: Vec<Value> = nativeview_demos::DEMOS
        .iter()
        .map(|spec| {
            let primitives: Vec<Value> = spec
                .primitives
                .iter()
                .map(|pref| {
                    json!({
                        "label": pref.label,
                        "docs_route": pref.docs_route,
                        "docs_url": canonical_url_for(links.root, pref.docs_route),
                    })
                })
                .collect();
            json!({
                "slug": spec.slug,
                "title": spec.title,
                "tagline": spec.tagline,
                "category": spec.category.label(),
                "category_slug": spec.category.slug(),
                "route": spec.route,
                "url": canonical_url_for(links.root, spec.route),
                "source_url": links.file_url(&format!("demos/{}.rs", spec.slug)),
                "default_frame": spec.default_frame.slug(),
                "primitives": primitives,
            })
        })
        .collect();
    serde_json::to_string_pretty(&demos)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize demos.json: {e}"))
}
