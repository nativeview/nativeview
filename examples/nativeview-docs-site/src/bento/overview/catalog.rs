//! Module directory catalog derived from the compiled docs site.
//!
//! Categories come from the separators in `docs/content/modules/_meta.toml`, module titles from
//! the same sidebar entries, and summaries from each module's `docs/index.mdx` frontmatter
//! `description`. Adding a module to the sidebar therefore adds it to the directory too.

use std::sync::Arc;

use nativeview_docs::try_use_docs_state;
use nativeview_mdx::{CompiledSite, NavNode};

use crate::site::{contains_ascii_ci, embedded_compiled_site};

/// Nav folder slug holding every module page.
const MODULES_SLUG: &str = "modules";
/// Content-route prefix of module pages (`/modules/<slug>`).
const MODULES_ROUTE_PREFIX: &str = "/modules/";

/// One module card in the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleEntry {
    /// Directory name under a colocated docs root (e.g. `"media-picker"`, `"i18n"`).
    pub slug: String,
    /// Sidebar title (e.g. `"Media Picker"`).
    pub title: String,
    /// Crate name (e.g. `"nativeview-media-picker"`).
    pub crate_name: String,
    /// Frontmatter description of the module overview page.
    pub description: String,
    /// Optional frontmatter badge (e.g. `"Rust-only"`).
    pub badge: Option<String>,
    /// Index into [`ModuleCatalog::categories`].
    pub category: usize,
}

impl ModuleEntry {
    /// Docs content route of the module overview page (e.g. `"/modules/camera"`).
    pub fn content_route(&self) -> String {
        format!("{MODULES_ROUTE_PREFIX}{}", self.slug)
    }

    fn matches_token(&self, token: &str) -> bool {
        contains_ascii_ci(&self.title, token)
            || contains_ascii_ci(&self.crate_name, token)
            || contains_ascii_ci(&self.description, token)
            || self.badge.as_deref().is_some_and(|b| contains_ascii_ci(b, token))
    }
}

/// Every documented module grouped by sidebar category.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleCatalog {
    /// Category labels in sidebar order.
    pub categories: Vec<String>,
    /// Modules in sidebar order.
    pub modules: Vec<ModuleEntry>,
}

impl ModuleCatalog {
    /// Catalog of the mounted docs site, or of the embedded `docs/content/` tree outside docs
    /// (static Skia exports).
    pub fn current() -> Self {
        let site = try_use_docs_state().map_or_else(embedded_compiled_site, |s| {
            s.with_untracked(|a| Arc::clone(&a.site))
        });
        Self::from_site(&site)
    }

    /// Walks the `modules` nav folder: each separator opens a category; each module folder
    /// (`<root>/<slug>/docs/` of [`nativeview_mdx::COLOCATED_DOCS_ROOTS`]) or single
    /// `/modules/<slug>` page becomes a module of the latest category.
    pub fn from_site(site: &CompiledSite) -> Self {
        let mut catalog = Self::default();
        let Some(children) = find_folder(&site.nav.items, MODULES_SLUG) else {
            return catalog;
        };
        for node in children {
            let (title, slug) = match node {
                NavNode::Separator { title } => {
                    catalog.categories.push(title.clone().unwrap_or_default());
                    continue;
                }
                NavNode::Folder { title, slug, .. } => (title, slug.as_str()),
                NavNode::Page { title, route, .. } => {
                    match route
                        .strip_prefix(MODULES_ROUTE_PREFIX)
                        .filter(|s| !s.is_empty() && !s.contains('/'))
                    {
                        Some(slug) => (title, slug),
                        None => continue,
                    }
                }
                NavNode::ExternalLink { .. } => continue,
            };
            let route = format!("{MODULES_ROUTE_PREFIX}{slug}");
            let Some(page) = site.pages.iter().find(|p| p.route == route) else {
                continue;
            };
            if catalog.categories.is_empty() {
                catalog.categories.push(String::from("Modules"));
            }
            let description = page.description.clone();
            let badge = page.frontmatter.badge.clone();
            catalog.modules.push(ModuleEntry {
                slug: slug.to_owned(),
                title: title.clone(),
                crate_name: format!("nativeview-{slug}"),
                description,
                badge,
                category: catalog.categories.len() - 1,
            });
        }
        catalog
    }

    /// Whether module `index` belongs to `category` (`None` = all) and contains every
    /// whitespace-separated `query` token in its title, crate name, or description.
    pub fn matches(&self, index: usize, category: Option<usize>, query: &str) -> bool {
        let Some(entry) = self.modules.get(index) else {
            return false;
        };
        category.is_none_or(|c| entry.category == c)
            && query.split_whitespace().all(|t| entry.matches_token(t))
    }

    /// Number of modules [`Self::matches`] accepts.
    pub fn count(&self, category: Option<usize>, query: &str) -> usize {
        (0..self.modules.len())
            .filter(|&i| self.matches(i, category, query))
            .count()
    }
}

fn find_folder<'a>(items: &'a [NavNode], slug: &str) -> Option<&'a [NavNode]> {
    items.iter().find_map(|node| match node {
        NavNode::Folder {
            slug: s, children, ..
        } if s == slug => Some(children.as_slice()),
        NavNode::Folder { children, .. } => find_folder(children, slug),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    fn catalog() -> ModuleCatalog {
        ModuleCatalog::from_site(&embedded_compiled_site())
    }

    fn index_of(c: &ModuleCatalog, slug: &str) -> usize {
        c.modules
            .iter()
            .position(|m| m.slug == slug)
            .unwrap_or_else(|| panic!("module '{slug}' missing from catalog"))
    }

    #[test]
    fn covers_every_documented_module_exactly_once() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let all_colocated = nativeview_mdx::colocated_crates(&repo_root).expect("colocated docs crates");
        let mut on_disk: BTreeSet<String> = BTreeSet::new();
        for krate in &all_colocated {
            let is_module_crate = krate.rel_dir.starts_with("packages/modules/")
                && repo_root.join(&krate.rel_dir).join("Cargo.toml").is_file();
            if is_module_crate || krate.has_docs {
                assert!(
                    repo_root.join(krate.docs_rel()).join("index.mdx").is_file(),
                    "colocated crate `{}` must ship `{}/index.mdx`",
                    krate.rel_dir,
                    krate.docs_rel()
                );
                on_disk.insert(krate.slug.clone());
            }
        }
        let c = catalog();
        let listed: BTreeSet<String> = c.modules.iter().map(|m| m.slug.clone()).collect();
        assert_eq!(listed.len(), c.modules.len(), "duplicate module in catalog");
        assert_eq!(
            listed, on_disk,
            "every packages/modules/<cap> crate and colocated `<root>/<slug>/docs/` crate must ship docs/index.mdx and appear in docs/content/modules/_meta.toml"
        );
    }

    #[test]
    fn categories_follow_sidebar_separators_and_entries_carry_metadata() {
        let c = catalog();
        assert_eq!(c.categories.len(), 7, "categories: {:?}", c.categories);
        for m in &c.modules {
            assert!(!m.title.is_empty(), "{} has no title", m.slug);
            assert!(
                !m.description.is_empty(),
                "{} has no frontmatter description",
                m.slug
            );
            assert_eq!(m.crate_name, format!("nativeview-{}", m.slug));
            assert!(m.category < c.categories.len());
        }
        let camera = &c.modules[index_of(&c, "camera")];
        assert_eq!(camera.title, "Camera");
        assert_eq!(c.categories[camera.category], "Media & Graphics");
        assert_eq!(camera.content_route(), "/modules/camera");
        let button = &c.modules[index_of(&c, "button")];
        assert_eq!(button.category, 0, "UI controls come first in the sidebar");
        let i18n = &c.modules[index_of(&c, "i18n")];
        assert_eq!(i18n.crate_name, "nativeview-i18n");
        assert_eq!(c.categories[i18n.category], "App Logic & Content");
        for slug in [
            "accessibility",
            "inspector",
            "island",
            "layout-yoga",
            "scroll-physics",
            "web-element",
            "web-html",
        ] {
            let idx = index_of(&c, slug);
            assert_eq!(c.modules[idx].badge.as_deref(), Some("Rust-only"), "{slug} should carry Rust-only badge");
            assert!(c.matches(idx, None, "rust-only"), "{slug} should match rust-only query");
        }
    }

    #[test]
    fn matches_filters_by_category_and_every_query_token() {
        let c = catalog();
        let camera = index_of(&c, "camera");
        let charts = index_of(&c, "charts");
        let media = c.modules[camera].category;
        let total = c.modules.len();

        assert_eq!(c.count(None, ""), total);
        assert_eq!(
            c.count(None, "   "),
            total,
            "blank query matches everything"
        );
        assert!(
            c.matches(camera, None, "CAMERA"),
            "case-insensitive title match"
        );
        assert!(c.matches(camera, Some(media), "camera"));
        assert!(!c.matches(camera, Some(0), "camera"), "wrong category");
        assert!(
            c.matches(charts, None, "nativeview-charts"),
            "crate name match"
        );
        assert!(
            c.matches(camera, None, "photo preview"),
            "all tokens in description"
        );
        assert!(
            !c.matches(camera, None, "photo zzzz"),
            "one missing token rejects"
        );
        assert_eq!(c.count(None, "zzzz-no-such-module"), 0);
        assert!(!c.matches(usize::MAX, None, ""), "out-of-range index");

        let per_category: usize = (0..c.categories.len()).map(|i| c.count(Some(i), "")).sum();
        assert_eq!(per_category, total, "categories partition the modules");
    }

    #[test]
    fn empty_site_yields_empty_catalog() {
        let site = CompiledSite::new(
            Vec::new(),
            nativeview_mdx::NavTree::default(),
            Default::default(),
            Default::default(),
        );
        assert_eq!(ModuleCatalog::from_site(&site), ModuleCatalog::default());
    }
}
