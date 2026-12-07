//! Navigation tree traversal helpers for [`crate::state::DocsAppState`].

use std::collections::BTreeSet;

use nativeview_mdx::NavNode;

pub(crate) fn collect_initially_collapsed(nodes: &[NavNode], out: &mut BTreeSet<String>) {
    for node in nodes {
        if let NavNode::Folder {
            slug,
            collapsed,
            children,
            ..
        } = node
        {
            if *collapsed {
                out.insert(slug.clone());
            }
            collect_initially_collapsed(children, out);
        }
    }
}

pub(crate) fn expand_ancestors_for_route(
    nodes: &[NavNode],
    target_route: &str,
    collapsed: &mut BTreeSet<String>,
) -> bool {
    for node in nodes {
        match node {
            NavNode::Page { route, .. } if route == target_route => return true,
            NavNode::Folder {
                slug,
                index_route,
                children,
                ..
            } if index_route.as_deref() == Some(target_route)
                || expand_ancestors_for_route(children, target_route, collapsed) =>
            {
                collapsed.remove(slug);
                return true;
            }
            _ => {}
        }
    }
    false
}

pub(crate) fn find_breadcrumbs(
    nodes: &[NavNode],
    target_route: &str,
    trail: &mut Vec<(String, String)>,
) -> bool {
    for node in nodes {
        match node {
            NavNode::Page { title, route, .. } if route == target_route => {
                trail.push((title.clone(), route.clone()));
                return true;
            }
            NavNode::Folder {
                title,
                index_route,
                children,
                ..
            } => {
                let folder_route = index_route.clone().unwrap_or_default();
                if index_route.as_deref() == Some(target_route) {
                    trail.push((title.clone(), folder_route));
                    return true;
                }
                trail.push((title.clone(), folder_route));
                if find_breadcrumbs(children, target_route, trail) {
                    return true;
                }
                trail.pop();
            }
            _ => {}
        }
    }
    false
}
