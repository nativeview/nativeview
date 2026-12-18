//! Pure sidebar tree shaping: category grouping under titled separators, in-place filtering, and
//! the first page a filter would open.

use nativeview_mdx::NavNode;

use crate::state::category_key;

/// A run of sidebar nodes under one separator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SidebarGroup {
    /// Category title (`None` for nodes before the first separator or under an untitled one).
    pub title: Option<String>,
    /// [`category_key`] of `title` (empty when untitled).
    pub key: String,
    /// Whether an untitled separator opened this group (rendered as a hairline divider).
    pub divider: bool,
    /// Nodes of the group, separators removed.
    pub items: Vec<NavNode>,
}

/// Splits `nodes` at every [`NavNode::Separator`] into [`SidebarGroup`]s, dropping empty groups.
pub(crate) fn group_by_category(nodes: Vec<NavNode>) -> Vec<SidebarGroup> {
    let mut groups = vec![SidebarGroup {
        title: None,
        key: String::new(),
        divider: false,
        items: Vec::new(),
    }];
    for node in nodes {
        match node {
            NavNode::Separator { title } => groups.push(SidebarGroup {
                key: title.as_deref().map(category_key).unwrap_or_default(),
                divider: title.is_none(),
                title,
                items: Vec::new(),
            }),
            other => {
                if let Some(group) = groups.last_mut() {
                    group.items.push(other);
                }
            }
        }
    }
    groups.retain(|g| !g.items.is_empty());
    groups
}

/// ASCII case-insensitive substring test (`needle` already trimmed).
pub(crate) fn matches_query(title: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    n.is_empty() || title.as_bytes().windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Keeps nodes whose title matches `query`: a matching folder keeps all its children, a folder
/// with matching descendants keeps only those. Separators stay so grouping still applies.
pub(crate) fn filter_nodes(nodes: &[NavNode], query: &str) -> Vec<NavNode> {
    let needle = query.trim();
    if needle.is_empty() {
        return nodes.to_vec();
    }
    nodes
        .iter()
        .filter_map(|node| match node {
            NavNode::Separator { .. } => Some(node.clone()),
            NavNode::Page { title, .. } | NavNode::ExternalLink { title, .. } => {
                matches_query(title, needle).then(|| node.clone())
            }
            NavNode::Folder { title, children, .. } => {
                if matches_query(title, needle) {
                    return Some(node.clone());
                }
                let kept = filter_nodes(children, needle);
                kept.iter()
                    .any(|c| !matches!(c, NavNode::Separator { .. }))
                    .then(|| {
                        let mut folder = node.clone();
                        if let NavNode::Folder { children, .. } = &mut folder {
                            *children = kept;
                        }
                        folder
                    })
            }
        })
        .collect()
}

/// Content route of the first page in `nodes` (depth-first), used by Enter in the filter.
pub(crate) fn first_route(nodes: &[NavNode]) -> Option<&str> {
    nodes.iter().find_map(|node| match node {
        NavNode::Page { route, .. } => Some(route.as_str()),
        NavNode::Folder {
            index_route,
            children,
            ..
        } => index_route.as_deref().or_else(|| first_route(children)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(title: &str) -> String {
        let mut slug = title.to_owned();
        slug.make_ascii_lowercase();
        slug
    }

    fn page(title: &str) -> NavNode {
        NavNode::Page {
            title: title.into(),
            route: format!("/m/{}", lower(title)),
            badge: None,
            icon: None,
        }
    }

    fn sep(title: Option<&str>) -> NavNode {
        NavNode::Separator {
            title: title.map(Into::into),
        }
    }

    fn folder(title: &str, children: Vec<NavNode>) -> NavNode {
        NavNode::Folder {
            title: title.into(),
            slug: lower(title),
            index_route: None,
            collapsed: false,
            badge: None,
            icon: None,
            children,
        }
    }

    fn nav() -> Vec<NavNode> {
        vec![
            page("Overview"),
            sep(Some("UI Controls")),
            page("Checkbox"),
            page("Toggle"),
            sep(Some("Empty")),
            sep(Some("Media")),
            folder("Camera", vec![page("Setup"), page("Capture")]),
            page("Video"),
            sep(None),
            page("Footer"),
        ]
    }

    #[test]
    fn groups_split_at_separators_and_drop_empty_ones() {
        let groups = group_by_category(nav());
        let shape: Vec<_> = groups
            .iter()
            .map(|g| (g.title.as_deref(), g.key.as_str(), g.divider, g.items.len()))
            .collect();
        assert_eq!(
            shape,
            vec![
                (None, "", false, 1),
                (Some("UI Controls"), "ui-controls", false, 2),
                (Some("Media"), "media", false, 2),
                (None, "", true, 1),
            ]
        );
        assert!(group_by_category(Vec::new()).is_empty());
    }

    #[test]
    fn filter_keeps_matches_and_their_folders() {
        let titles = |nodes: &[NavNode]| -> Vec<String> {
            nodes
                .iter()
                .map(|n| match n {
                    NavNode::Page { title, .. } => title.clone(),
                    NavNode::Folder { title, children, .. } => {
                        format!("{title}[{}]", children.len())
                    }
                    NavNode::Separator { title } => format!("--{}", title.as_deref().unwrap_or("")),
                    NavNode::ExternalLink { title, .. } => title.clone(),
                })
                .collect()
        };
        let hits = filter_nodes(&nav(), "  CAP ");
        assert_eq!(titles(&hits), ["--UI Controls", "--Empty", "--Media", "Camera[1]", "--"]);
        let grouped = group_by_category(hits);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].key, "media");

        let camera = filter_nodes(&nav(), "camera");
        assert!(camera.iter().any(|n| matches!(n, NavNode::Folder { children, .. } if children.len() == 2)));
        assert!(group_by_category(filter_nodes(&nav(), "zzz")).is_empty());
        assert_eq!(filter_nodes(&nav(), " ").len(), nav().len());
    }

    #[test]
    fn first_route_descends_into_folders() {
        assert_eq!(first_route(&filter_nodes(&nav(), "setup")), Some("/m/setup"));
        assert_eq!(first_route(&nav()), Some("/m/overview"));
        assert_eq!(first_route(&[sep(None)]), None);
    }
}
