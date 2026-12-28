//! Pointer drag-to-reorder & reparent engine, drop-zone hit-testing, and stationary hover-expand.

use std::collections::BTreeSet;
use std::rc::Rc;

use nativeview_abi::DurationUs;
use nativeview_engine::devtools::{SourcePlace, SourcePlacement, TreeNodeInfo, TreeSnapshot};
use nativeview_reactive::untrack;
use nativeview_view::{FrameJob, FrameRank, FrameShare, FrameStep, MountCx, register_frame_job};

use super::matching::{is_editable_source_place, same_source_file, structural_place_of};
use super::types::{DropTarget, DropValidity, HoverExpandState, TreeDragState};
use crate::state::DevToolsState;

/// Minimum pointer movement distance (logical px) before a pointer-down promotes to an active drag.
pub const DRAG_THRESHOLD_PX: f32 = 4.0;

/// Hover dwell duration (ms) over a collapsed container before auto-expanding it during drag.
pub const HOVER_EXPAND_DELAY_MS: u64 = 450;

/// Visual drag feedback applied to one row in the Elements tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowDragFeedback {
    /// Row is neither the active drag source nor the hovered drop target.
    None,
    /// Row is the element currently being dragged.
    DraggingSource,
    /// Valid `Before` drop target (2px accent line above row with leading dot).
    DropBefore,
    /// Valid `After` drop target (2px accent line below row with leading dot).
    DropAfter,
    /// Valid `InsideLast` drop target (accent outline ring around target container).
    DropInsideValid,
    /// Refused drop target (muted prohibition ring).
    DropInvalid,
}

/// Returns `true` when pointer distance from `(start_x, start_y)` reaches [`DRAG_THRESHOLD_PX`].
pub fn exceeds_drag_threshold(start_x: f32, start_y: f32, x: f32, y: f32) -> bool {
    let dx = x - start_x;
    let dy = y - start_y;
    (dx * dx + dy * dy) >= DRAG_THRESHOLD_PX * DRAG_THRESHOLD_PX
}

/// Maps a normalized `[0.0, 1.0]` vertical position within a row to a [`SourcePlacement`]:
/// top 25% -> `Before`, middle 50% -> `InsideLast`, bottom 25% -> `After`.
pub fn compute_drop_zone_norm(norm_y: f32) -> SourcePlacement {
    if norm_y < 0.25 {
        SourcePlacement::Before
    } else if norm_y > 0.75 {
        SourcePlacement::After
    } else {
        SourcePlacement::InsideLast
    }
}

/// Computes the drop zone for `pointer_y` inside a row spanning `[row_top, row_top + row_height]`.
pub fn compute_drop_zone(pointer_y: f32, row_top: f32, row_height: f32) -> SourcePlacement {
    if row_height <= 0.0 {
        return SourcePlacement::InsideLast;
    }
    let norm_y = ((pointer_y - row_top) / row_height).clamp(0.0, 1.0);
    compute_drop_zone_norm(norm_y)
}

/// Returns `true` when `candidate_id` equals `ancestor_id` or is a descendant of `ancestor_id`.
pub fn is_descendant_of(tree: &TreeSnapshot, candidate_id: u32, ancestor_id: u32) -> bool {
    if candidate_id == ancestor_id {
        return true;
    }
    let mut cur = candidate_id;
    for _ in 0..256 {
        let Some(node) = tree.nodes.iter().find(|n| n.node_id.raw() == cur) else {
            return false;
        };
        let parent = node.parent_id.raw();
        if parent == 0 || parent == cur {
            return false;
        }
        if parent == ancestor_id {
            return true;
        }
        cur = parent;
    }
    false
}

/// Returns `true` when `node` can accept child elements (`InsideLast` drop target).
pub fn can_accept_children(node: &TreeNodeInfo) -> bool {
    if node.child_count > 0 {
        return true;
    }
    if node.text_preview.is_some() {
        return false;
    }
    const LEAF_TABLES: &[&str] = &[
        "nv.text",
        "Text",
        "nv.leaf",
        "LeafNode",
        "nv.image",
        "nv.svg",
        "nv.icon",
        "nv.separator",
        "nv.spacer",
        "nv.input",
        "nv.text_input",
        "nv.checkbox",
        "nv.toggle",
        "nv.slider",
        "nv.progress",
        "nv.gauge",
    ];
    !LEAF_TABLES
        .iter()
        .any(|t| node.primary_table.eq_ignore_ascii_case(t))
}

/// Validates dropping `(source_id, source_place)` onto `target` at `placement`.
pub fn validate_drop_target(
    tree: &TreeSnapshot,
    source_id: u32,
    source_place: &SourcePlace,
    target: &TreeNodeInfo,
    placement: SourcePlacement,
) -> DropValidity {
    let tid = target.node_id.raw();
    let Some(target_place) = structural_place_of(target, None).filter(is_editable_source_place)
    else {
        return DropValidity::Invalid {
            node_id: tid,
            reason: "Target is not in editable app source".to_owned(),
        };
    };
    if !same_source_file(&source_place.file, &target_place.file) {
        return DropValidity::Invalid {
            node_id: tid,
            reason: "Cannot move elements across files".to_owned(),
        };
    }
    if is_descendant_of(tree, tid, source_id) {
        return DropValidity::Invalid {
            node_id: tid,
            reason: "Cannot drop an element inside itself".to_owned(),
        };
    }
    let is_inside = matches!(
        placement,
        SourcePlacement::InsideFirst | SourcePlacement::InsideLast | SourcePlacement::InsideAt(_)
    );
    if is_inside && !can_accept_children(target) {
        return DropValidity::Invalid {
            node_id: tid,
            reason: format!("<{}> cannot contain children", target.primary_table),
        };
    }
    DropValidity::Valid(DropTarget {
        node_id: tid,
        place: target_place,
        placement,
    })
}

/// Pure hover-to-auto-expand timer step for collapsed container rows.
///
/// Returns `(next_state, Some(node_id_to_expand))` once `now_ms - started_ms >= 450`.
pub fn update_hover_expand(
    prev: Option<HoverExpandState>,
    target_id: Option<u32>,
    placement: Option<SourcePlacement>,
    is_collapsed_container: bool,
    now_ms: u64,
) -> (Option<HoverExpandState>, Option<u32>) {
    let Some(tid) = target_id else {
        return (None, None);
    };
    if placement != Some(SourcePlacement::InsideLast) || !is_collapsed_container {
        return (None, None);
    }
    if let Some(state) = prev
        && state.node_id == tid
    {
        if !state.expanded && now_ms.saturating_sub(state.started_ms) >= HOVER_EXPAND_DELAY_MS {
            return (
                Some(HoverExpandState {
                    node_id: tid,
                    started_ms: state.started_ms,
                    expanded: true,
                }),
                Some(tid),
            );
        }
        return (Some(state), None);
    }
    (
        Some(HoverExpandState {
            node_id: tid,
            started_ms: now_ms,
            expanded: false,
        }),
        None,
    )
}

/// Cross-platform monotonic milliseconds clock preferring event timestamps, then the engine's
/// cross-platform `work_clock_us` (covering both native and `wasm32`).
pub(crate) fn monotonic_now_ms(event_ts_us: Option<u64>) -> u64 {
    if let Some(us) = event_ts_us
        && us >= 1_000
    {
        return us / 1_000;
    }
    nativeview_engine::ext::frame::work_clock_us()
        .map(|us| us / 1_000)
        .unwrap_or(0)
}

struct HoverExpandJob {
    state: DevToolsState,
}

impl FrameJob for HoverExpandJob {
    fn rank(&self) -> FrameRank {
        FrameRank::OnScreen
    }

    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: DurationUs(500),
            max_steps: 1,
        }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.state.fire_scheduled_hover_expand();
        FrameStep::Done
    }
}

impl DevToolsState {
    pub(crate) fn install_hover_expand_job(&self) {
        if let Some(handle) = register_frame_job(HoverExpandJob {
            state: self.clone(),
        }) {
            self.source
                .structure
                .hover_expand_job
                .set(Some(Rc::new(handle)));
        }
    }

    fn cancel_hover_expand_timer(&self) {
        if let Some(handle) = untrack(|| self.source.structure.hover_expand_job.get()) {
            handle.cancel();
        }
    }

    fn fire_scheduled_hover_expand(&self) {
        let Some(mut drag) = untrack(|| self.source.structure.drag.get()) else {
            return;
        };
        if !drag.active {
            return;
        }
        let Some(mut hover) = drag.hover_expand else {
            return;
        };
        if hover.expanded {
            return;
        }
        hover.expanded = true;
        drag.hover_expand = Some(hover);
        self.source.structure.drag.set(Some(drag));
        let mut set = untrack(|| self.collapsed.get());
        if set.remove(&hover.node_id) {
            self.collapsed.set(set);
        }
    }

    /// Records the vertical pre-scroll layout bounds `(top, height)` of a tree row for drag hit-testing.
    pub(crate) fn record_tree_row_rect(&self, node_id: u32, top: f32, height: f32) {
        if height <= 0.0 {
            return;
        }
        let mut rects = untrack(|| self.source.structure.row_rects.get());
        let entry = (top, height);
        if rects.get(&node_id).copied() != Some(entry) {
            rects.insert(node_id, entry);
            self.source.structure.row_rects.set(rects);
        }
    }

    /// Prunes stale row rects for nodes no longer present in `snap`.
    pub(crate) fn prune_stale_tree_row_rects(&self, snap: &TreeSnapshot) {
        let live: BTreeSet<u32> = snap.nodes.iter().map(|n| n.node_id.raw()).collect();
        let mut rects = untrack(|| self.source.structure.row_rects.get());
        let before = rects.len();
        rects.retain(|id, _| live.contains(id));
        if rects.len() != before {
            self.source.structure.row_rects.set(rects);
        }
    }

    /// Records the vertical scroll offset of `nv-devtools-tree-list`.
    pub(crate) fn record_tree_scroll_top(&self, scroll_y: f32) {
        let clean = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
        if (untrack(|| self.source.structure.tree_scroll_top.get()) - clean).abs() > 0.25 {
            self.source.structure.tree_scroll_top.set(clean);
        }
    }

    /// Records the Elements tree pane viewport size for clamping floating popovers.
    pub(crate) fn record_tree_pane_size(&self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            let prev = untrack(|| self.source.structure.pane_size.get());
            if (prev.0 - width).abs() > 0.5 || (prev.1 - height).abs() > 0.5 {
                self.source.structure.pane_size.set((width, height));
            }
        }
    }

    /// Records the outer `nv-devtools-root` viewport size for clamping root-hoisted overlays.
    pub(crate) fn record_root_size(&self, width: f32, height: f32) {
        if width > 0.0 && height > 0.0 {
            let prev = untrack(|| self.source.structure.root_size.get());
            if (prev.0 - width).abs() > 0.5 || (prev.1 - height).abs() > 0.5 {
                self.source.structure.root_size.set((width, height));
            }
        }
    }

    /// Begins a potential pointer drag for `node_id` (inactive until movement reaches 4px).
    pub fn begin_tree_drag_candidate(&self, node_id: u32, x: f32, y: f32) {
        self.begin_tree_drag_candidate_with_buttons(node_id, x, y, 0);
    }

    pub(crate) fn begin_tree_drag_candidate_with_buttons(
        &self,
        node_id: u32,
        x: f32,
        y: f32,
        buttons: u16,
    ) {
        self.source.structure.suppress_next_press.set(false);
        if !untrack(|| self.has_source()) {
            return;
        }
        let info = untrack(|| {
            let detail = self.detail.get();
            self.tree.with(|t| {
                let node = t
                    .as_ref()?
                    .nodes
                    .iter()
                    .find(|n| n.node_id.raw() == node_id)?;
                let place =
                    structural_place_of(node, detail.as_ref()).filter(is_editable_source_place)?;
                let label = node
                    .component
                    .clone()
                    .unwrap_or_else(|| format!("<{}>", node.primary_table));
                Some((place, label))
            })
        });
        let Some((source_place, source_label)) = info else {
            return;
        };
        self.source.structure.drag.set(Some(TreeDragState {
            source_id: node_id,
            source_place,
            source_label,
            start_x: x,
            start_y: y,
            pointer_x: x,
            pointer_y: y,
            saw_pressed_buttons: buttons != 0,
            active: false,
            drop: None,
            hover_expand: None,
        }));
    }

    pub(crate) fn handle_tree_drag_move_event(
        &self,
        x: f32,
        y: f32,
        buttons: u16,
        hovered_row: Option<(u32, Option<f32>)>,
        now_ms: u64,
    ) {
        if let Some(mut drag) = untrack(|| self.source.structure.drag.get()) {
            if buttons != 0 && !drag.saw_pressed_buttons {
                drag.saw_pressed_buttons = true;
                self.source.structure.drag.set(Some(drag.clone()));
            }
            if drag.active && drag.saw_pressed_buttons && (buttons & 1) == 0 {
                self.cancel_tree_drag();
                return;
            }
        }
        self.update_tree_drag_pointer(x, y, hovered_row, now_ms);
    }

    /// Updates an active or pending tree drag with a pointer sample at `(x, y)`.
    pub fn update_tree_drag_pointer(
        &self,
        x: f32,
        y: f32,
        hovered_row: Option<(u32, Option<f32>)>,
        now_ms: u64,
    ) {
        let Some(mut drag) = untrack(|| self.source.structure.drag.get()) else {
            return;
        };
        drag.pointer_x = x;
        drag.pointer_y = y;
        if !drag.active {
            if !exceeds_drag_threshold(drag.start_x, drag.start_y, x, y) {
                self.source.structure.drag.set(Some(drag));
                return;
            }
            drag.active = true;
            self.source.structure.context_menu.set(None);
        }

        let prev_hover_id = drag.hover_expand.map(|h| h.node_id);
        let resolved = hovered_row.or_else(|| self.hit_test_tree_row_by_y(y));
        let mut expand_id: Option<u32> = None;
        if let Some((target_id, norm_y)) = resolved {
            let placement = norm_y.map(compute_drop_zone_norm).unwrap_or_else(|| {
                self.visual_row_bounds(target_id)
                    .map_or(SourcePlacement::InsideLast, |(top, h)| {
                        compute_drop_zone(y, top, h)
                    })
            });
            let (validity, is_collapsed_container) = untrack(|| {
                let collapsed = self.collapsed.get().contains(&target_id);
                let result = self.tree.with(|t| {
                    let tree = t.as_ref()?;
                    let target = tree.nodes.iter().find(|n| n.node_id.raw() == target_id)?;
                    let v = validate_drop_target(
                        tree,
                        drag.source_id,
                        &drag.source_place,
                        target,
                        placement,
                    );
                    Some((v, collapsed && target.child_count > 0))
                });
                result.unwrap_or((
                    DropValidity::Invalid {
                        node_id: target_id,
                        reason: "Unknown target node".to_owned(),
                    },
                    false,
                ))
            });
            let valid_placement = match &validity {
                DropValidity::Valid(dt) => Some(dt.placement),
                DropValidity::Invalid { .. } => None,
            };
            let (next_hover, expand) = update_hover_expand(
                drag.hover_expand,
                Some(target_id),
                valid_placement,
                is_collapsed_container,
                now_ms,
            );
            drag.hover_expand = next_hover;
            drag.drop = Some(validity);
            expand_id = expand;
        } else {
            drag.drop = None;
            drag.hover_expand = None;
        }
        let schedule_new = drag
            .hover_expand
            .filter(|h| !h.expanded && prev_hover_id != Some(h.node_id));
        let had_hover = drag.hover_expand.is_some();
        self.source.structure.drag.set(Some(drag));
        if schedule_new.is_some() {
            if let Some(handle) = untrack(|| self.source.structure.hover_expand_job.get()) {
                handle.request_after(HOVER_EXPAND_DELAY_MS as u32);
            }
        } else if !had_hover {
            self.cancel_hover_expand_timer();
        }
        if let Some(tid) = expand_id {
            self.cancel_hover_expand_timer();
            let mut set = untrack(|| self.collapsed.get());
            if set.remove(&tid) {
                self.collapsed.set(set);
            }
        }
    }

    fn visual_row_bounds(&self, node_id: u32) -> Option<(f32, f32)> {
        let cur_scroll = untrack(|| self.source.structure.tree_scroll_top.get());
        let (top, height) =
            untrack(|| self.source.structure.row_rects.get().get(&node_id).copied())?;
        Some((top - cur_scroll, height))
    }

    fn hit_test_tree_row_by_y(&self, y: f32) -> Option<(u32, Option<f32>)> {
        let visible: BTreeSet<u32> = untrack(|| self.visible_tree_rows())
            .into_iter()
            .map(|r| r.node_id.raw())
            .collect();
        let cur_scroll = untrack(|| self.source.structure.tree_scroll_top.get());
        let rects = untrack(|| self.source.structure.row_rects.get());
        for (nid, (top, height)) in rects {
            if !visible.contains(&nid) || height <= 0.0 {
                continue;
            }
            let visual_top = top - cur_scroll;
            if y >= visual_top && y <= visual_top + height {
                let norm = ((y - visual_top) / height).clamp(0.0, 1.0);
                return Some((nid, Some(norm)));
            }
        }
        None
    }

    /// Commits an active valid tree drag on pointer release, returning `true` if a move was sent.
    pub fn finish_tree_drag(&self) -> bool {
        self.cancel_hover_expand_timer();
        let Some(drag) = untrack(|| self.source.structure.drag.get()) else {
            return false;
        };
        self.source.structure.drag.set(None);
        if drag.active {
            self.source.structure.suppress_next_press.set(true);
            if let Some(DropValidity::Valid(target)) = drag.drop {
                self.move_element(drag.source_place, target.place, target.placement);
                return true;
            }
        }
        false
    }

    /// Consumes a one-shot press suppression set immediately after an active drag finishes so
    /// synthetic mouse clicks on the drop row do not overwrite `focus_place` selection.
    pub(crate) fn consume_suppressed_tree_press(&self) -> bool {
        if untrack(|| self.source.structure.suppress_next_press.get()) {
            self.source.structure.suppress_next_press.set(false);
            return true;
        }
        false
    }

    /// Cancels any pending or active tree drag without sending an edit.
    pub fn cancel_tree_drag(&self) {
        self.cancel_hover_expand_timer();
        if untrack(|| self.source.structure.drag.with(Option::is_some)) {
            self.source.structure.drag.set(None);
        }
    }

    /// Returns the active [`TreeDragState`] when a drag has crossed the threshold.
    pub fn active_tree_drag(&self) -> Option<TreeDragState> {
        self.source.structure.drag.get().filter(|d| d.active)
    }

    /// Computes visual [`RowDragFeedback`] for `node_id` during an active drag.
    pub fn drag_indicator_for_row(&self, node_id: u32) -> RowDragFeedback {
        let Some(drag) = self.active_tree_drag() else {
            return RowDragFeedback::None;
        };
        if drag.source_id == node_id {
            return RowDragFeedback::DraggingSource;
        }
        match drag.drop {
            Some(DropValidity::Valid(dt)) if dt.node_id == node_id => match dt.placement {
                SourcePlacement::Before => RowDragFeedback::DropBefore,
                SourcePlacement::After => RowDragFeedback::DropAfter,
                SourcePlacement::InsideFirst
                | SourcePlacement::InsideLast
                | SourcePlacement::InsideAt(_) => RowDragFeedback::DropInsideValid,
            },
            Some(DropValidity::Invalid { node_id: tid, .. }) if tid == node_id => {
                RowDragFeedback::DropInvalid
            }
            _ => RowDragFeedback::None,
        }
    }
}
