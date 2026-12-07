//! Recursive internal tree operations for [`super::state::DockTreeState`].

use crate::focus::Orientation;

use super::state::{DockGroupId, DockNode, DockPanel, DockSplitId, DockZone};

pub(super) fn collect_panel_ids<K: Clone>(node: &DockNode<K>, out: &mut Vec<K>) {
    match node {
        DockNode::Group { panels, .. } => {
            for p in panels {
                out.push(p.id.clone());
            }
        }
        DockNode::Split { first, second, .. } => {
            collect_panel_ids(first, out);
            collect_panel_ids(second, out);
        }
    }
}

pub(super) fn strip_duplicate_panels<K: Clone + Eq>(
    node: DockNode<K>,
    seen: &mut Vec<K>,
) -> Option<DockNode<K>> {
    match node {
        DockNode::Group {
            id,
            panels,
            active,
        } => {
            let mut kept = Vec::with_capacity(panels.len());
            for p in panels {
                if !seen.iter().any(|s| s == &p.id) {
                    seen.push(p.id.clone());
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
