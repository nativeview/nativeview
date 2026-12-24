//! `SiteSource`, deterministic `NavTree`, and flattened `PrevNext` pagination builder.

#[cfg(feature = "compile")]
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[cfg(not(feature = "compile"))]
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

#[cfg(feature = "compile")]
use crate::ast::CompiledPage;
#[cfg(feature = "compile")]
pub use crate::meta_toml::{MetaEntry, parse_meta_toml};

/// Repository-relative roots whose `<root>/<slug>/docs/` folders are mounted as the docs-site
/// `modules/<slug>/` section: capability modules and framework SDK crates. Slugs must be unique
/// across roots.
pub const COLOCATED_DOCS_ROOTS: &[&str] = &["packages/modules", "packages/framework"];

/// One `<root>/<slug>/` crate directory below a [`COLOCATED_DOCS_ROOTS`] root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColocatedCrate {
    /// Directory name; also the `/modules/<slug>` route segment.
    pub slug: String,
    /// Repository-relative crate directory (e.g. `"packages/framework/i18n"`).
    pub rel_dir: String,
    /// Whether the crate ships a `docs/` folder mounted at `modules/<slug>/`.
    pub has_docs: bool,
}

impl ColocatedCrate {
    /// Repository-relative `docs/` folder (e.g. `"packages/framework/i18n/docs"`).
    pub fn docs_rel(&self) -> String {
        format!("{}/docs", self.rel_dir)
    }
}

/// Lists every crate directory under [`COLOCATED_DOCS_ROOTS`] below `repo_root`, sorted by slug.
/// Missing roots are skipped.
///
/// # Errors
///
/// Fails when two crates with a `docs/` folder share a slug, since both would mount at
/// `modules/<slug>/`.
pub fn colocated_crates(repo_root: &Path) -> Result<Vec<ColocatedCrate>, String> {
    let mut out = Vec::new();
    for &root in COLOCATED_DOCS_ROOTS {
        let Ok(entries) = std::fs::read_dir(repo_root.join(root)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(slug) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if slug.starts_with('.') || !path.is_dir() {
                continue;
            }
            out.push(ColocatedCrate {
                rel_dir: format!("{root}/{slug}"),
                has_docs: path.join("docs").is_dir(),
                slug,
            });
        }
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug).then_with(|| a.rel_dir.cmp(&b.rel_dir)));
    let mut documented = out.iter().filter(|c| c.has_docs).peekable();
    while let Some(a) = documented.next() {
        if let Some(b) = documented.peek().filter(|b| b.slug == a.slug) {
            return Err(format!(
                "docs slug `{}` is mounted by both `{}` and `{}`",
                a.slug, a.rel_dir, b.rel_dir
            ));
        }
    }
    Ok(out)
}

/// In-memory or filesystem-backed collection of `.md`, `.mdx`, and `_meta.toml` files.
#[derive(Debug, Clone, Default)]
pub struct SiteSource {
    /// Relative POSIX path (e.g. `"index.mdx"`, `"guides/_meta.toml"`) -> UTF-8 source.
    pub files: BTreeMap<String, String>,
}

impl SiteSource {
    /// Creates an empty in-memory [`SiteSource`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a file into the in-memory site source (normalizing path separators to `/`).
    pub fn insert(&mut self, path: impl Into<String>, content: impl Into<String>) -> &mut Self {
        let norm = normalize_rel_path(&path.into());
        self.files.insert(norm, content.into());
        self
    }

    /// Recursively load `.md`, `.mdx`, and `_meta.toml` files from a directory on disk.
    pub fn from_dir(root: &Path) -> io::Result<Self> {
        let mut source = Self::new();
        walk_dir(root, root, &mut source)?;
        Ok(source)
    }

    /// Iterate over all Markdown/MDX document entries `(relative_path, content)`.
    pub fn doc_files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files
            .iter()
            .filter(|(p, _)| p.ends_with(".md") || p.ends_with(".mdx"))
            .map(|(p, c)| (p.as_str(), c.as_str()))
    }

    /// Look up the `_meta.toml` for a folder (`""` for root, `"guides"` for `guides/_meta.toml`).
    pub fn meta_for_dir(&self, dir: &str) -> Option<&str> {
        let key = if dir.is_empty() {
            "_meta.toml".to_string()
        } else {
            format!("{dir}/_meta.toml")
        };
        self.files.get(&key).map(String::as_str)
    }
}

fn walk_dir(root: &Path, current: &Path, out: &mut SiteSource) -> io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(current)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let ft = entry.file_type()?;
        if ft.is_dir() {
            walk_dir(root, &path, out)?;
        } else if ft.is_file()
            && (name_str == "_meta.toml" || name_str.ends_with(".md") || name_str.ends_with(".mdx"))
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let content = std::fs::read_to_string(&path)?;
            out.insert(rel, content);
        }
    }
    Ok(())
}

pub(crate) fn normalize_rel_path(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

/// Convert a relative `.md`/`.mdx` path into a canonical site route.
pub fn route_from_source_path(path: &str) -> String {
    let norm = normalize_rel_path(path);
    let without_ext = norm
        .strip_suffix(".mdx")
        .or_else(|| norm.strip_suffix(".md"))
        .unwrap_or(&norm);
    if without_ext == "index" || without_ext.is_empty() {
        return "/".to_string();
    }
    if let Some(dir) = without_ext.strip_suffix("/index") {
        if dir.is_empty() {
            return "/".to_string();
        }
        return format!("/{dir}");
    }
    format!("/{without_ext}")
}

/// Deterministic sidebar navigation tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NavTree {
    /// Top-level ordered navigation nodes.
    pub items: Vec<NavNode>,
}

/// Node in a [`NavTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavNode {
    /// Single documentation page link.
    Page {
        /// Display title in the sidebar.
        title: String,
        /// Normalized page route.
        route: String,
        /// Optional badge text.
        badge: Option<String>,
        /// Optional icon identifier.
        icon: Option<String>,
    },
    /// Collapsible folder grouping child pages and nested folders.
    Folder {
        /// Folder display title.
        title: String,
        /// Directory slug name.
        slug: String,
        /// Optional index page route for clicking the folder header.
        index_route: Option<String>,
        /// Whether the folder starts collapsed.
        collapsed: bool,
        /// Optional badge text.
        badge: Option<String>,
        /// Optional icon identifier.
        icon: Option<String>,
        /// Ordered child navigation nodes.
        children: Vec<NavNode>,
    },
    /// Visual section divider with an optional label.
    Separator {
        /// Optional uppercase section label.
        title: Option<String>,
    },
    /// External link entry pointing outside the docs site.
    ExternalLink {
        /// Display title.
        title: String,
        /// Destination URL.
        href: String,
        /// Optional badge text.
        badge: Option<String>,
        /// Optional icon identifier.
        icon: Option<String>,
    },
}

/// Single link in a flattened pagination trail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavLink {
    /// Page title shown on the pagination button.
    pub title: String,
    /// Normalized destination route.
    pub route: String,
}

/// Previous / next page links for a given route.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrevNext {
    /// Previous page in sidebar traversal order.
    pub prev: Option<NavLink>,
    /// Next page in sidebar traversal order.
    pub next: Option<NavLink>,
}

/// Build a deterministic [`NavTree`] and flattened [`PrevNext`] pagination map.
#[cfg(feature = "compile")]
pub fn build_navigation(
    source: &SiteSource,
    pages: &[CompiledPage],
) -> (NavTree, BTreeMap<String, PrevNext>) {
    let mut page_by_path: HashMap<&str, &CompiledPage> = HashMap::new();
    for p in pages {
        page_by_path.insert(p.source_path.as_str(), p);
    }

    let items = build_dir_nodes("", source, &page_by_path);
    let nav = NavTree { items };

    let mut flat: Vec<NavLink> = Vec::new();
    flatten_nav_links(&nav.items, &mut flat);

    let mut prev_next = BTreeMap::new();
    for (idx, link) in flat.iter().enumerate() {
        let prev = idx.checked_sub(1).and_then(|i| flat.get(i)).cloned();
        let next = flat.get(idx + 1).cloned();
        prev_next.insert(link.route.clone(), PrevNext { prev, next });
    }

    (nav, prev_next)
}

#[cfg(feature = "compile")]
fn build_dir_nodes(
    dir: &str,
    source: &SiteSource,
    page_by_path: &HashMap<&str, &CompiledPage>,
) -> Vec<NavNode> {
    let mut direct_pages: BTreeMap<String, &CompiledPage> = BTreeMap::new();
    let mut child_dirs: BTreeSet<String> = BTreeSet::new();
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };

    for (&path, &page) in page_by_path {
        let Some(rel) = path.strip_prefix(&prefix) else {
            continue;
        };
        if let Some((sub, _)) = rel.split_once('/') {
            child_dirs.insert(sub.to_string());
        } else {
            let stem = rel
                .strip_suffix(".mdx")
                .or_else(|| rel.strip_suffix(".md"))
                .unwrap_or(rel);
            direct_pages.insert(stem.to_string(), page);
        }
    }

    let meta_entries = source
        .meta_for_dir(dir)
        .map(parse_meta_toml)
        .unwrap_or_default();

    let mut nodes = Vec::new();
    let mut consumed_pages: BTreeSet<String> = BTreeSet::new();
    let mut consumed_dirs: BTreeSet<String> = BTreeSet::new();

    for entry in &meta_entries {
        if entry.hidden {
            consumed_pages.insert(entry.key.clone());
            consumed_dirs.insert(entry.key.clone());
            continue;
        }
        if entry.separator {
            nodes.push(NavNode::Separator {
                title: entry.title.clone(),
            });
            continue;
        }
        if let Some(href) = &entry.href {
            nodes.push(NavNode::ExternalLink {
                title: entry
                    .title
                    .clone()
                    .unwrap_or_else(|| titleize_slug(&entry.key)),
                href: href.clone(),
                badge: entry.badge.clone(),
                icon: entry.icon.clone(),
            });
            continue;
        }
        if child_dirs.contains(&entry.key) {
            consumed_dirs.insert(entry.key.clone());
            let sub_dir = if dir.is_empty() {
                entry.key.clone()
            } else {
                format!("{dir}/{}", entry.key)
            };
            nodes.push(build_folder_node(
                &entry.key,
                &sub_dir,
                Some(entry),
                source,
                page_by_path,
            ));
        } else if let Some(&page) = direct_pages.get(&entry.key) {
            consumed_pages.insert(entry.key.clone());
            nodes.push(NavNode::Page {
                title: entry.title.clone().unwrap_or_else(|| page.title.clone()),
                route: page.route.clone(),
                badge: entry
                    .badge
                    .clone()
                    .or_else(|| page.frontmatter.badge.clone()),
                icon: entry.icon.clone().or_else(|| page.frontmatter.icon.clone()),
            });
        }
    }

    let mut leftovers: Vec<(i64, String, NavNode)> = Vec::new();
    for (stem, &page) in &direct_pages {
        if consumed_pages.contains(stem) || (stem == "index" && !dir.is_empty()) {
            continue;
        }
        let order = page.frontmatter.order.unwrap_or(i64::MAX);
        leftovers.push((
            order,
            stem.clone(),
            NavNode::Page {
                title: page.title.clone(),
                route: page.route.clone(),
                badge: page.frontmatter.badge.clone(),
                icon: page.frontmatter.icon.clone(),
            },
        ));
    }

    for sub in &child_dirs {
        if consumed_dirs.contains(sub) {
            continue;
        }
        let sub_dir = if dir.is_empty() {
            sub.clone()
        } else {
            format!("{dir}/{sub}")
        };
        let index_order = find_dir_index(&sub_dir, page_by_path)
            .and_then(|p| p.frontmatter.order)
            .unwrap_or(i64::MAX);
        let folder = build_folder_node(sub, &sub_dir, None, source, page_by_path);
        leftovers.push((index_order, sub.clone(), folder));
    }

    leftovers.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, node) in leftovers {
        nodes.push(node);
    }

    nodes
}

#[cfg(feature = "compile")]
fn find_dir_index<'a>(
    dir: &str,
    page_by_path: &HashMap<&str, &'a CompiledPage>,
) -> Option<&'a CompiledPage> {
    let mdx = format!("{dir}/index.mdx");
    let md = format!("{dir}/index.md");
    page_by_path
        .get(mdx.as_str())
        .or_else(|| page_by_path.get(md.as_str()))
        .copied()
}

#[cfg(feature = "compile")]
fn build_folder_node(
    slug: &str,
    sub_dir: &str,
    meta: Option<&MetaEntry>,
    source: &SiteSource,
    page_by_path: &HashMap<&str, &CompiledPage>,
) -> NavNode {
    let index_page = find_dir_index(sub_dir, page_by_path);
    let title = meta
        .and_then(|m| m.title.clone())
        .or_else(|| index_page.map(|p| p.title.clone()))
        .unwrap_or_else(|| titleize_slug(slug));
    let children = build_dir_nodes(sub_dir, source, page_by_path);
    let badge = meta
        .and_then(|m| m.badge.clone())
        .or_else(|| index_page.and_then(|p| p.frontmatter.badge.clone()));
    let icon = meta
        .and_then(|m| m.icon.clone())
        .or_else(|| index_page.and_then(|p| p.frontmatter.icon.clone()));
    // A folder holding nothing but its own index page is a single page: render it as one row
    // instead of a `Folder > Overview` pair.
    if let Some(idx) = index_page {
        let only_index = match children.as_slice() {
            [] => true,
            [NavNode::Page { route, .. }] => route == &idx.route,
            _ => false,
        };
        if only_index {
            return NavNode::Page {
                title,
                route: idx.route.clone(),
                badge,
                icon,
            };
        }
    }
    let index_listed_in_children = index_page.is_some_and(|idx| {
        children
            .iter()
            .any(|c| matches!(c, NavNode::Page { route, .. } if route == &idx.route))
    });
    NavNode::Folder {
        title,
        slug: slug.to_string(),
        index_route: (!index_listed_in_children)
            .then(|| index_page.map(|p| p.route.clone()))
            .flatten(),
        collapsed: meta.is_some_and(|m| m.collapsed),
        badge,
        icon,
        children,
    }
}

#[cfg(feature = "compile")]
fn flatten_nav_links(nodes: &[NavNode], out: &mut Vec<NavLink>) {
    for node in nodes {
        match node {
            NavNode::Page { title, route, .. } => {
                if !out.iter().any(|l| l.route == *route) {
                    out.push(NavLink {
                        title: title.clone(),
                        route: route.clone(),
                    });
                }
            }
            NavNode::Folder {
                title,
                index_route,
                children,
                ..
            } => {
                if let Some(route) = index_route
                    && !out.iter().any(|l| l.route == *route)
                {
                    out.push(NavLink {
                        title: title.clone(),
                        route: route.clone(),
                    });
                }
                flatten_nav_links(children, out);
            }
            NavNode::Separator { .. } | NavNode::ExternalLink { .. } => {}
        }
    }
}

#[cfg(feature = "compile")]
fn titleize_slug(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(all(test, feature = "compile"))]
mod tests {
    use super::*;
    use crate::compile_document;

    fn nav_of(files: &[(&str, &str)]) -> (NavTree, BTreeMap<String, PrevNext>) {
        let mut source = SiteSource::new();
        for (path, content) in files {
            source.insert(*path, *content);
        }
        let pages: Vec<CompiledPage> = source
            .doc_files()
            .map(|(p, c)| compile_document(&route_from_source_path(p), p, c))
            .collect();
        build_navigation(&source, &pages)
    }

    #[test]
    fn colocated_crates_sort_across_roots_and_reject_duplicate_docs_slugs() {
        let tmp = std::env::temp_dir().join(format!("nv-mdx-colocated-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(colocated_crates(&tmp), Ok(Vec::new()), "missing roots are skipped");

        for dir in [
            "packages/modules/camera/docs",
            "packages/modules/storage/src",
            "packages/framework/i18n/docs",
            "packages/framework/storage/src",
            "packages/framework/.hidden/docs",
        ] {
            std::fs::create_dir_all(tmp.join(dir)).unwrap();
        }
        std::fs::write(tmp.join("packages/framework/README.md"), "not a crate").unwrap();
        let crates = colocated_crates(&tmp).expect("undocumented duplicate slugs are allowed");
        let summary: Vec<(&str, &str, bool)> = crates
            .iter()
            .map(|c| (c.slug.as_str(), c.rel_dir.as_str(), c.has_docs))
            .collect();
        assert_eq!(
            summary,
            [
                ("camera", "packages/modules/camera", true),
                ("i18n", "packages/framework/i18n", true),
                ("storage", "packages/framework/storage", false),
                ("storage", "packages/modules/storage", false),
            ]
        );
        assert_eq!(crates[1].docs_rel(), "packages/framework/i18n/docs");

        std::fs::create_dir_all(tmp.join("packages/framework/camera/docs")).unwrap();
        let err = colocated_crates(&tmp).expect_err("two docs folders for one slug");
        assert!(
            err.contains("`camera`")
                && err.contains("packages/framework/camera")
                && err.contains("packages/modules/camera"),
            "{err}"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn folder_omits_duplicate_index_route_when_listed_as_child() {
        let (nav, _) = nav_of(&[
            ("camera/_meta.toml", "index = \"Overview\"\nsetup = \"Setup\"\n"),
            ("camera/index.mdx", "---\ntitle: \"Camera\"\n---\n# Camera\n"),
            ("camera/setup.mdx", "---\ntitle: \"Setup\"\n---\n# Setup\n"),
        ]);
        assert_eq!(nav.items.len(), 1);
        match &nav.items[0] {
            NavNode::Folder { index_route, children, .. } => {
                assert_eq!(*index_route, None);
                assert!(matches!(&children[0], NavNode::Page { title, route, .. } if title == "Overview" && route == "/camera"));
            }
            other => panic!("expected Folder, got {other:?}"),
        }
    }

    #[test]
    fn index_only_folders_flatten_into_pages() {
        let (nav, prev_next) = nav_of(&[
            ("_meta.toml", "checkbox = { title = \"Checkbox\", badge = \"new\" }\nstepper = {}\nbare = {}\n"),
            ("checkbox/_meta.toml", "index = \"Overview\"\n"),
            ("checkbox/index.mdx", "---\ntitle: \"Checkbox Module\"\n---\n# Checkbox\n"),
            ("stepper/_meta.toml", "index = \"Stepper\"\n"),
            ("stepper/index.mdx", "---\ntitle: \"Stepper\"\nicon: \"plus\"\n---\n# Stepper\n"),
            ("bare/index.mdx", "---\ntitle: \"Bare\"\n---\n# Bare\n"),
        ]);
        let pages: Vec<_> = nav
            .items
            .iter()
            .map(|n| match n {
                NavNode::Page { title, route, badge, icon } => {
                    (title.as_str(), route.as_str(), badge.as_deref(), icon.as_deref())
                }
                other => panic!("expected flattened Page, got {other:?}"),
            })
            .collect();
        assert_eq!(
            pages,
            vec![
                ("Checkbox", "/checkbox", Some("new"), None),
                ("Stepper", "/stepper", None, Some("plus")),
                ("Bare", "/bare", None, None),
            ]
        );
        assert_eq!(prev_next["/checkbox"].next.as_ref().map(|l| l.route.as_str()), Some("/stepper"));
        assert_eq!(prev_next["/stepper"].prev.as_ref().map(|l| l.title.as_str()), Some("Checkbox"));
    }

    #[test]
    fn folders_with_more_than_their_index_stay_folders() {
        let (nav, _) = nav_of(&[
            ("guides/index.mdx", "---\ntitle: \"Guides\"\n---\n# Guides\n"),
            ("guides/intro.mdx", "---\ntitle: \"Intro\"\n---\n# Intro\n"),
            ("solo/_meta.toml", "page = \"Only\"\n"),
            ("solo/page.mdx", "---\ntitle: \"Only\"\n---\n# Only\n"),
        ]);
        assert!(matches!(&nav.items[0], NavNode::Folder { slug, index_route, children, .. }
            if slug == "guides" && index_route.as_deref() == Some("/guides") && children.len() == 1));
        // No index page: the single child is not the folder's own page, so the folder stays.
        assert!(matches!(&nav.items[1], NavNode::Folder { slug, index_route: None, children, .. }
            if slug == "solo" && children.len() == 1));
    }
}
