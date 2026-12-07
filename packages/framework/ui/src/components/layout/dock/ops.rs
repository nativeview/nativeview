//! Recursive internal tree operations for [`super::state::DockTreeState`].

use std::hash::Hash;

use nativeview_abi::hash::HashSet;

use crate::focus::Orientation;

use super::state::{DockGroupId, DockNode, DockPanel, DockSplitId, DockZone};

pub(super) fn collect_panel_ids<K: Clone + Eq + Hash>(node: &DockNode<K>, out: &mut HashSet<K>) {
    match node {
        DockNode::Group { panels, .. } => {
            for p in panels {
                out.insert(p.id.clone());
            }
        }
        DockNode::Split { first, second, .. } => {
            collect_panel_ids(first, out);
            collect_panel_ids(second, out);
        }
    }
}

pub(super) fn collect_group_ids<K>(node: &DockNode<K>, out: &mut Vec<DockGroupId>) {
    match node {
        DockNode::Group { id, .. } => out.push(*id),
        DockNode::Split { first, second, .. } => {
            collect_group_ids(first, out);
            collect_group_ids(second, out);
        }
    }
}

pub(super) fn strip_duplicate_panels<K: Clone + Eq + Hash>(
    node: DockNode<K>,
    seen: &mut HashSet<K>,
) -> Option<DockNode<K>> {
    match node {
        DockNode::Group {
            id,
            panels,
            active,
        } => {
            let mut kept = Vec::with_capacity(panels.len());
            for p in panels {
                if seen.insert(p.id.clone()) {
                    kept.push(p);
                }
            }
            if kept.is_empty() {
                None
            } else {
                Some(DockNode::Group {
                    id,
                    active: active.min(kept.len() - 1),
                    panels: kept,
                })
            }
        }
        DockNode::Split {
            id,
            orientation,
            ratio,
            first,
            second,
        } => {
            let l = strip_duplicate_panels(*first, seen);
            let r = strip_duplicate_panels(*second, seen);
            match (l, r) {
                (Some(f), Some(s)) => Some(DockNode::Split {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            }
        }
    }
}

pub(super) fn max_depth<K>(node: &DockNode<K>) -> usize {
    match node {
        DockNode::Group { .. } => 0,
        DockNode::Split { first, second, .. } => 1 + max_depth(first).max(max_depth(second)),
    }
}

pub(super) fn group_depth<K>(node: &DockNode<K>, target: DockGroupId) -> Option<usize> {
    match node {
        DockNode::Group { id, .. } => (*id == target).then_some(0),
        DockNode::Split { first, second, .. } => group_depth(first, target)
            .or_else(|| group_depth(second, target))
            .map(|d| d + 1),
    }
}

/// Computes `target`'s depth after collapsing `removed_group` (assuming `removed_group` is a
/// single-panel group being emptied). Returns `(removed_found, target_depth)`.
pub(super) fn projected_depth_after_group_collapse<K>(
    node: &DockNode<K>,
    removed_group: DockGroupId,
    target: DockGroupId,
) -> (bool, Option<usize>) {
    match node {
        DockNode::Group { id, .. } => {
            if *id == removed_group {
                (true, None)
            } else if *id == target {
                (false, Some(0))
            } else {
                (false, None)
            }
        }
        DockNode::Split { first, second, .. } => {
            let (l_rem, l_tgt) =
                projected_depth_after_group_collapse(first, removed_group, target);
            let (r_rem, r_tgt) =
                projected_depth_after_group_collapse(second, removed_group, target);
            let l_is_leaf_removed = matches!(
                first.as_ref(),
                DockNode::Group { id, .. } if *id == removed_group
            );
            let r_is_leaf_removed = matches!(
                second.as_ref(),
                DockNode::Group { id, .. } if *id == removed_group
            );
            let tgt = if l_is_leaf_removed {
                r_tgt
            } else if r_is_leaf_removed {
                l_tgt
            } else {
                l_tgt.or(r_tgt).map(|d| d + 1)
            };
            (l_rem || r_rem, tgt)
        }
    }
}

fn collect_all_panels<K>(node: DockNode<K>, out: &mut Vec<DockPanel<K>>) {
    match node {
        DockNode::Group { panels, .. } => out.extend(panels),
        DockNode::Split { first, second, .. } => {
            collect_all_panels(*first, out);
            collect_all_panels(*second, out);
        }
    }
}

/// Collapses any subtree exceeding `max_allowed_depth` into a single leaf `Group`, preserving
/// every panel without loss.
pub(super) fn clamp_tree_depth<K>(node: DockNode<K>, max_allowed_depth: usize) -> DockNode<K> {
    if max_depth(&node) <= max_allowed_depth {
        return node;
    }
    match node {
        g @ DockNode::Group { .. } => g,
        DockNode::Split {
            id,
            orientation,
            ratio,
            first,
            second,
        } => {
            if max_allowed_depth == 0 {
                let mut panels = Vec::new();
                collect_all_panels(*first, &mut panels);
                collect_all_panels(*second, &mut panels);
                DockNode::Group {
                    id: DockGroupId(1),
                    panels,
                    active: 0,
                }
            } else {
                DockNode::Split {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(clamp_tree_depth(*first, max_allowed_depth - 1)),
                    second: Box::new(clamp_tree_depth(*second, max_allowed_depth - 1)),
                }
            }
        }
    }
}

pub(super) fn renumber_node<K>(node: &mut DockNode<K>, next_g: &mut u32, next_s: &mut u32) {
    match node {
        DockNode::Group { id, .. } => {
            *id = DockGroupId(*next_g);
            *next_g += 1;
        }
        DockNode::Split {
            id, first, second, ..
        } => {
            *id = DockSplitId(*next_s);
            *next_s += 1;
            renumber_node(first, next_g, next_s);
            renumber_node(second, next_g, next_s);
        }
    }
}

pub(super) fn count_groups<K>(node: &DockNode<K>) -> usize {
    match node {
        DockNode::Group { .. } => 1,
        DockNode::Split { first, second, .. } => count_groups(first) + count_groups(second),
    }
}

pub(super) fn count_panels<K>(node: &DockNode<K>) -> usize {
    match node {
        DockNode::Group { panels, .. } => panels.len(),
        DockNode::Split { first, second, .. } => count_panels(first) + count_panels(second),
    }
}

pub(super) fn find_panel_in<K: Eq>(node: &DockNode<K>, panel_id: &K) -> Option<(DockGroupId, usize)> {
    match node {
        DockNode::Group { id, panels, .. } => panels
            .iter()
            .position(|p| &p.id == panel_id)
            .map(|idx| (*id, idx)),
        DockNode::Split { first, second, .. } => {
            find_panel_in(first, panel_id).or_else(|| find_panel_in(second, panel_id))
        }
    }
}

pub(super) fn find_group_in<K>(
    node: &DockNode<K>,
    group_id: DockGroupId,
) -> Option<(&[DockPanel<K>], usize)> {
    match node {
        DockNode::Group { id, panels, active } if *id == group_id => Some((panels, *active)),
        DockNode::Group { .. } => None,
        DockNode::Split { first, second, .. } => {
            find_group_in(first, group_id).or_else(|| find_group_in(second, group_id))
        }
    }
}

pub(super) fn find_group_mut<K>(
    node: &mut DockNode<K>,
    group_id: DockGroupId,
) -> Option<(&mut Vec<DockPanel<K>>, &mut usize)> {
    match node {
        DockNode::Group { id, panels, active } if *id == group_id => Some((panels, active)),
        DockNode::Group { .. } => None,
        DockNode::Split { first, second, .. } => {
            if let Some(hit) = find_group_mut(first, group_id) {
                Some(hit)
            } else {
                find_group_mut(second, group_id)
            }
        }
    }
}

pub(super) fn find_split_ratio<K>(node: &DockNode<K>, split_id: DockSplitId) -> Option<f32> {
    match node {
        DockNode::Group { .. } => None,
        DockNode::Split {
            id,
            ratio,
            first,
            second,
            ..
        } => {
            if *id == split_id {
                Some(*ratio)
            } else {
                find_split_ratio(first, split_id).or_else(|| find_split_ratio(second, split_id))
            }
        }
    }
}

pub(super) fn find_split_ratio_mut<K>(
    node: &mut DockNode<K>,
    split_id: DockSplitId,
) -> Option<&mut f32> {
    match node {
        DockNode::Group { .. } => None,
        DockNode::Split {
            id,
            ratio,
            first,
            second,
            ..
        } => {
            if *id == split_id {
                Some(ratio)
            } else if let Some(hit) = find_split_ratio_mut(first, split_id) {
                Some(hit)
            } else {
                find_split_ratio_mut(second, split_id)
            }
        }
    }
}

pub(super) fn insert_split_at<K>(
    node: DockNode<K>,
    target_group: DockGroupId,
    new_gid: DockGroupId,
    new_sid: DockSplitId,
    panel: &mut Option<DockPanel<K>>,
    zone: DockZone,
) -> (DockNode<K>, bool) {
    match node {
        DockNode::Group { id, panels, active } if id == target_group => {
            let Some(p) = panel.take() else {
                return (DockNode::Group { id, panels, active }, false);
            };
            let existing = DockNode::Group { id, panels, active };
            let incoming = DockNode::Group {
                id: new_gid,
                panels: vec![p],
                active: 0,
            };
            let (orientation, first, second) = match zone {
                DockZone::Left => (Orientation::Horizontal, incoming, existing),
                DockZone::Right | DockZone::Center => (Orientation::Horizontal, existing, incoming),
                DockZone::Top => (Orientation::Vertical, incoming, existing),
                DockZone::Bottom => (Orientation::Vertical, existing, incoming),
            };
            (
                DockNode::Split {
                    id: new_sid,
                    orientation,
                    ratio: 0.5,
                    first: Box::new(first),
                    second: Box::new(second),
                },
                true,
            )
        }
        other @ DockNode::Group { .. } => (other, false),
        DockNode::Split {
            id,
            orientation,
            ratio,
            first,
            second,
        } => {
            let (first_node, done) =
                insert_split_at(*first, target_group, new_gid, new_sid, panel, zone);
            if done {
                return (
                    DockNode::Split {
                        id,
                        orientation,
                        ratio,
                        first: Box::new(first_node),
                        second,
                    },
                    true,
                );
            }
            let (second_node, done_right) =
                insert_split_at(*second, target_group, new_gid, new_sid, panel, zone);
            (
                DockNode::Split {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(first_node),
                    second: Box::new(second_node),
                },
                done_right,
            )
        }
    }
}

pub(super) fn remove_panel_node<K: Eq>(
    node: DockNode<K>,
    panel_id: &K,
    require_closable: bool,
) -> (Option<DockNode<K>>, Option<DockPanel<K>>) {
    match node {
        DockNode::Group {
            id,
            mut panels,
            mut active,
        } => {
            let Some(pos) = panels.iter().position(|p| &p.id == panel_id) else {
                return (Some(DockNode::Group { id, panels, active }), None);
            };
            if require_closable && !panels[pos].closable {
                return (Some(DockNode::Group { id, panels, active }), None);
            }
            let removed = panels.remove(pos);
            if panels.is_empty() {
                (None, Some(removed))
            } else {
                if active >= panels.len() {
                    active = panels.len() - 1;
                } else if pos < active {
                    active -= 1;
                }
                (Some(DockNode::Group { id, panels, active }), Some(removed))
            }
        }
        DockNode::Split {
            id,
            orientation,
            ratio,
            first,
            second,
        } => {
            let (first_opt, removed) = remove_panel_node(*first, panel_id, require_closable);
            if removed.is_some() {
                let next = match first_opt {
                    Some(f) => Some(DockNode::Split {
                        id,
                        orientation,
                        ratio,
                        first: Box::new(f),
                        second,
                    }),
                    None => Some(*second),
                };
                return (next, removed);
            }
            let (second_opt, removed) = remove_panel_node(*second, panel_id, require_closable);
            let next = match (first_opt, second_opt) {
                (Some(f), Some(s)) => Some(DockNode::Split {
                    id,
                    orientation,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            };
            (next, removed)
        }
    }
}
