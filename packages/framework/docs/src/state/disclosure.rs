//! Sidebar disclosure state: collapsed folders, collapsed categories (titled
//! [`NavNode::Separator`] groups), the in-place filter query, and a revision counter that the
//! reactive layer mirrors so every disclosure change re-renders the sidebar.

use std::collections::BTreeSet;

use nativeview_mdx::NavNode;

/// Stable key of a sidebar category derived from its separator title (`"UI Controls & Inputs"`
/// -> `"ui-controls-inputs"`); also the category's `test_id` suffix.
pub fn category_key(title: &str) -> String {
    let mut key = String::with_capacity(title.len());
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            key.push(c.to_ascii_lowercase());
        } else if !key.is_empty() && !key.ends_with('-') {
            key.push('-');
        }
    }
    while key.ends_with('-') {
        key.pop();
    }
    key
}

/// Which sidebar groups are collapsed and what the sidebar filter currently holds.
///
/// Categories start collapsed except the one holding the active route; folders inside a titled
/// category also start collapsed unless they contain the active route (or are explicitly toggled
/// open), while top-level folders outside categories follow their `_meta.toml` `collapsed` flag.
/// Navigating reveals the target's folders and categories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidebarDisclosure {
    collapsed_folders: BTreeSet<String>,
    collapsed_categories: BTreeSet<String>,
    filter: String,
    rev: u64,
}

impl SidebarDisclosure {
    /// Initial disclosure for `nav`, revealing `active_content_route` when given.
    pub fn new(nav: &[NavNode], active_content_route: Option<&str>) -> Self {
        let mut out = Self::default();
        collect_initial(nav, &mut out.collapsed_folders, &mut out.collapsed_categories, false);
        if let Some(route) = active_content_route {
            out.reveal(nav, route);
        }
        out.rev = 0;
        out
    }

    /// Expands every folder and category on the path to `content_route`.
    pub fn reveal(&mut self, nav: &[NavNode], content_route: &str) {
        let before = (self.collapsed_folders.len(), self.collapsed_categories.len());
        expand_path(
            nav,
            content_route,
            &mut self.collapsed_folders,
            &mut self.collapsed_categories,
        );
        if before != (self.collapsed_folders.len(), self.collapsed_categories.len()) {
            self.bump();
        }
    }

    /// Flips a folder between collapsed and expanded.
    pub fn toggle_folder(&mut self, slug: &str) {
        toggle(&mut self.collapsed_folders, slug);
        self.bump();
    }

    /// Flips a category between collapsed and expanded.
    pub fn toggle_category(&mut self, key: &str) {
        toggle(&mut self.collapsed_categories, key);
        self.bump();
    }

    /// `true` when the folder `slug` is collapsed. An active filter expands everything.
    pub fn is_folder_collapsed(&self, slug: &str) -> bool {
        self.filter.trim().is_empty() && self.collapsed_folders.contains(slug)
    }

    /// `true` when the category `key` is collapsed. An active filter expands everything.
    pub fn is_category_collapsed(&self, key: &str) -> bool {
        self.filter.trim().is_empty() && self.collapsed_categories.contains(key)
    }

    /// Current sidebar filter query.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Replaces the sidebar filter query.
    pub fn set_filter(&mut self, query: String) {
        if self.filter != query {
            self.filter = query;
            self.bump();
        }
    }

    /// Monotonic revision bumped on every visible disclosure change.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    fn bump(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }
}

fn toggle(set: &mut BTreeSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}

fn collect_initial(
    nodes: &[NavNode],
    folders: &mut BTreeSet<String>,
    cats: &mut BTreeSet<String>,
    mut in_category: bool,
) {
    for node in nodes {
        match node {
            NavNode::Folder {
                slug,
                collapsed,
                children,
                ..
            } => {
                if *collapsed || in_category {
                    folders.insert(slug.clone());
                }
                collect_initial(children, folders, cats, in_category);
            }
            NavNode::Separator { title: Some(title) } => {
                in_category = true;
                cats.insert(category_key(title));
            }
            _ => {}
        }
    }
}

/// Expands the folders and categories on the path to `target`; returns whether it was found.
fn expand_path(
    nodes: &[NavNode],
    target: &str,
    folders: &mut BTreeSet<String>,
    cats: &mut BTreeSet<String>,
) -> bool {
    let mut category: Option<String> = None;
    for node in nodes {
        let found = match node {
            NavNode::Separator { title } => {
                category = title.as_deref().map(category_key);
                false
            }
            NavNode::Page { route, .. } => route == target,
            NavNode::Folder {
                slug,
                index_route,
                children,
                ..
            } => {
                let hit = index_route.as_deref() == Some(target)
                    || expand_path(children, target, folders, cats);
                if hit {
                    folders.remove(slug);
                }
                hit
            }
            NavNode::ExternalLink { .. } => false,
        };
        if found {
            if let Some(key) = &category {
                cats.remove(key);
            }
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, route: &str) -> NavNode {
        NavNode::Page {
            title: title.into(),
            route: route.into(),
            badge: None,
            icon: None,
        }
    }

    fn sep(title: &str) -> NavNode {
        NavNode::Separator {
            title: Some(title.into()),
        }
    }

    fn nav() -> Vec<NavNode> {
        vec![
            page("Overview", "/modules"),
            sep("UI Controls & Inputs"),
            page("Checkbox", "/modules/checkbox"),
            sep("Media & Graphics"),
            NavNode::Folder {
                title: "Camera".into(),
                slug: "camera".into(),
                index_route: None,
                collapsed: true,
                badge: None,
                icon: None,
                children: vec![page("Overview", "/modules/camera"), page("Setup", "/modules/camera/setup")],
            },
        ]
    }

    #[test]
    fn category_keys_are_kebab_slugs() {
        assert_eq!(category_key("UI Controls & Inputs"), "ui-controls-inputs");
        assert_eq!(category_key("  Web, Interop & A11y "), "web-interop-a11y");
        assert_eq!(category_key("&&"), "");
    }

    #[test]
    fn categories_start_collapsed_except_the_active_one() {
        let d = SidebarDisclosure::new(&nav(), Some("/modules"));
        assert!(d.is_category_collapsed("ui-controls-inputs"));
        assert!(d.is_category_collapsed("media-graphics"));
        assert!(d.is_folder_collapsed("camera"));
        assert_eq!(d.rev(), 0);

        let d = SidebarDisclosure::new(&nav(), Some("/modules/camera/setup"));
        assert!(d.is_category_collapsed("ui-controls-inputs"));
        assert!(!d.is_category_collapsed("media-graphics"));
        assert!(!d.is_folder_collapsed("camera"));
    }

    #[test]
    fn sibling_folders_inside_active_category_start_collapsed_unless_active_or_toggled() {
        let nav = vec![
            page("Overview", "/modules"),
            sep("Media & Graphics"),
            NavNode::Folder {
                title: "Camera".into(),
                slug: "camera".into(),
                index_route: Some("/modules/camera".into()),
                collapsed: false,
                badge: None,
                icon: None,
                children: vec![page("Getting Started", "/modules/camera/getting-started")],
            },
            NavNode::Folder {
                title: "Video".into(),
                slug: "video".into(),
                index_route: Some("/modules/video".into()),
                collapsed: false,
                badge: None,
                icon: None,
                children: vec![page("Playback", "/modules/video/playback")],
            },
            NavNode::Folder {
                title: "Charts".into(),
                slug: "charts".into(),
                index_route: Some("/modules/charts".into()),
                collapsed: false,
                badge: None,
                icon: None,
                children: vec![page("Line", "/modules/charts/line")],
            },
        ];

        let mut d = SidebarDisclosure::new(&nav, Some("/modules/camera/getting-started"));
        assert!(!d.is_category_collapsed("media-graphics"));
        assert!(!d.is_folder_collapsed("camera"), "active folder must be expanded");
        assert!(d.is_folder_collapsed("video"), "sibling folder must stay collapsed");
        assert!(d.is_folder_collapsed("charts"), "sibling folder must stay collapsed");

        // User explicitly expands a sibling folder: stays open until toggled back.
        d.toggle_folder("video");
        assert!(!d.is_folder_collapsed("video"));
        assert!(d.is_folder_collapsed("charts"));
    }

    #[test]
    fn reveal_toggle_and_filter_bump_the_revision() {
        let nav = nav();
        let mut d = SidebarDisclosure::new(&nav, None);
        d.reveal(&nav, "/modules/checkbox");
        assert!(!d.is_category_collapsed("ui-controls-inputs"));
        assert_eq!(d.rev(), 1);
        d.reveal(&nav, "/modules/checkbox");
        assert_eq!(d.rev(), 1, "revealing an open path changes nothing");
        d.toggle_category("ui-controls-inputs");
        assert!(d.is_category_collapsed("ui-controls-inputs"));
        d.set_filter("cam".into());
        assert!(!d.is_category_collapsed("ui-controls-inputs"), "a filter expands everything");
        assert!(!d.is_folder_collapsed("camera"));
        assert_eq!(d.rev(), 3);
        d.set_filter("cam".into());
        assert_eq!(d.rev(), 3);
        d.set_filter("  ".into());
        assert!(d.is_category_collapsed("ui-controls-inputs"));
    }
}
