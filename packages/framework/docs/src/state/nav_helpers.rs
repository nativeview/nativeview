//! Navigation tree traversal helpers for [`crate::state::DocsAppState`].

use nativeview_mdx::NavNode;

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
