//! Reactive controller of a dock ([`DockHandle`], [`use_dock_state`]).

use nativeview_codec::CodecError;
use nativeview_primitives::{SplitMetrics, SplitSide};
use nativeview_reactive::{LocalSignal, Signal, StoredValue, batch};
use nativeview_tables::tables::Side;

use super::config::{DockCenterDrop, DockSizeConstraints};
use super::drag::{DockDragSession, DockDropTarget, Hit};
use super::layout::{DockLayoutGeometry, DockRect, DockViewport};
use super::node::{DockAction, DockGroupId, DockPanel, DockSplitId, DockZone};
use super::state::DockTreeState;

/// Copyable reactive handle owning a [`DockTreeState<K>`] with one revision signal per kind of change, for one
/// [`super::DockLayout`]. No change mounts a panel again that stays in the dock.
///
/// What people hold, and what is to take the focus, only name panels, groups and splits. What these are is asked when it
/// is needed, and every change of the layout goes through [`Self::solve`], which ends what has lost its subject.
pub struct DockHandle<K: Clone + Eq + 'static> {
    state: StoredValue<DockTreeState<K>>,
    /// Always belongs to `state`.
    pub(super) geometry: LocalSignal<DockLayoutGeometry>,
    pub(super) drag: LocalSignal<Option<DockDragSession<K>>>,
    /// Where the pointer is that drags a panel, in the coordinates of the geometry. Beside `drag`, because nobody has to
    /// hear of a move within a zone.
    pointer: StoredValue<(f32, f32)>,
    /// What the [`super::DockLayout`] does with a panel in the middle of another one.
    center_drop: StoredValue<DockCenterDrop>,
    /// The divider that a pointer holds, as it was when the pointer went down.
    pub(super) divider: StoredValue<Option<(DockSplitId, SplitMetrics)>>,
    /// The panel that is to have the focus after the next commit.
    focus_wish: StoredValue<Option<K>>,
    /// How many wishes there were.
    focus_requests: LocalSignal<u32>,
    structure_rev: Signal<u64>,
    ratio_rev: Signal<u64>,
    tab_rev: Signal<u64>,
    maximize_rev: Signal<u64>,
    collapse_rev: Signal<u64>,
}

impl<K: Clone + Eq + 'static> Copy for DockHandle<K> {}

impl<K: Clone + Eq + 'static> Clone for DockHandle<K> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

/// Allocates a scope-owned [`DockHandle<K>`] initialized from `initial`.
pub fn use_dock_state<K: Clone + Eq + 'static>(initial: DockTreeState<K>) -> DockHandle<K> {
    DockHandle {
        geometry: LocalSignal::new(DockLayoutGeometry::of(&initial, DockViewport::default())),
        state: StoredValue::new(initial),
        drag: LocalSignal::new(None),
        pointer: StoredValue::new((f32::NAN, f32::NAN)),
        center_drop: StoredValue::new(DockCenterDrop::default()),
        divider: StoredValue::new(None),
        focus_wish: StoredValue::new(None),
        focus_requests: LocalSignal::new(0),
        structure_rev: Signal::new(0),
        ratio_rev: Signal::new(0),
        tab_rev: Signal::new(0),
        maximize_rev: Signal::new(0),
        collapse_rev: Signal::new(0),
    }
}

fn bump(revision: Signal<u64>) {
    revision.set(revision.peek().wrapping_add(1));
}

impl<K: Clone + Eq + 'static> DockHandle<K> {
    #[inline]
    pub(super) fn with_state<Out>(&self, f: impl FnOnce(&DockTreeState<K>) -> Out) -> Out {
        self.state.with(f)
    }

    /// [`Self::with_state`] for what depends on which panels there are, which are in front and which are folded: tracks
    /// that.
    pub(super) fn with_panels<Out>(&self, f: impl FnOnce(&DockTreeState<K>) -> Out) -> Out {
        for revision in [self.structure_rev, self.tab_rev, self.collapse_rev] {
            revision.get();
        }
        self.with_state(f)
    }

    /// Changes the tree and tells of it: `f` says whether it did. A change of what is maximized or folded that comes
    /// with it is told too.
    fn change(&self, revision: Signal<u64>, f: impl FnOnce(&mut DockTreeState<K>) -> bool) -> bool {
        let (is_new, is_other_maximized) = self.state.with_mut(|state| {
            let maximized = state.maximized_group();
            (f(state), state.maximized_group() != maximized)
        });
        if is_new {
            batch(|| {
                bump(revision);
                if is_other_maximized && revision != self.maximize_rev {
                    bump(self.maximize_rev);
                }
                if revision != self.tab_rev {
                    self.solve();
                }
            });
        }
        is_new
    }

    /// Brings everything that follows from the tree and the viewport up to date.
    fn solve(&self) {
        self.geometry.with_mut(|geometry| self.state.with(|state| geometry.solve(state)));
        if let Some(drag) = self.drag.peek() {
            let carried = self.geometry.with_untracked(|geometry| {
                self.with_state(|state| drag.carried_over(state, geometry, self.pointer.get(), self.center_drop.get()))
            });
            self.drag.set(carried);
        }
        if self.divider.get().is_some_and(|(id, _)| self.with_state(|state| state.split_at(id).is_none())) {
            self.divider.set(None);
        }
    }

    pub(super) fn set_viewport(&self, viewport: DockViewport) {
        batch(|| {
            self.geometry.with_mut(|geometry| geometry.resize(viewport));
            self.solve();
        });
    }

    pub(super) fn set_center_drop(&self, center_drop: DockCenterDrop) {
        self.center_drop.set(center_drop);
        batch(|| self.solve());
    }

    /// Ends what people hold. The layout may be gone already, and the handle with it.
    pub(super) fn let_go(&self) {
        let _ = self.drag.try_set(None);
        let _ = self.divider.try_set(None);
    }

    /// Where everything is now, from the size that the [`super::DockLayout`] has.
    pub fn geometry(&self) -> DockLayoutGeometry {
        self.geometry.get()
    }

    /// Revision signal bumped on structural mutations (split/merge/add/move/close/replace).
    #[inline]
    pub fn structure_rev_signal(&self) -> Signal<u64> {
        self.structure_rev
    }

    /// Revision signal bumped on split divider ratio updates.
    #[inline]
    pub fn ratio_rev_signal(&self) -> Signal<u64> {
        self.ratio_rev
    }

    /// Revision signal bumped on active-tab changes.
    #[inline]
    pub fn tab_rev_signal(&self) -> Signal<u64> {
        self.tab_rev
    }

    /// Revision signal bumped when another group is maximized, or none.
    #[inline]
    pub fn maximize_rev_signal(&self) -> Signal<u64> {
        self.maximize_rev
    }

    /// Revision signal bumped when a group folds to its spine or opens.
    #[inline]
    pub fn collapse_rev_signal(&self) -> Signal<u64> {
        self.collapse_rev
    }

    /// Returns a cloned snapshot of the current [`DockTreeState<K>`].
    pub fn snapshot(&self) -> DockTreeState<K> {
        self.with_state(Clone::clone)
    }

    /// Replaces the entire layout tree cleanly (e.g. after [`DockTreeState::decode_binary`]). The same ids name other
    /// groups and splits afterwards, so this ends a drag.
    pub fn replace_layout(&self, next: DockTreeState<K>) {
        batch(|| {
            self.let_go();
            let is_other_folded = self.with_state(|state| state.folded() != next.folded());
            self.change(self.structure_rev, |state| {
                *state = next;
                true
            });
            if is_other_folded {
                bump(self.collapse_rev);
            }
        });
    }

    /// Returns the total number of tab groups.
    pub fn group_count(&self) -> usize {
        self.with_state(DockTreeState::group_count)
    }

    /// Returns the total number of docked panels.
    pub fn panel_count(&self) -> usize {
        self.with_state(DockTreeState::panel_count)
    }

    /// Returns the currently maximized group, if any.
    pub fn maximized_group(&self) -> Option<DockGroupId> {
        self.with_state(DockTreeState::maximized_group)
    }

    /// Returns the active panel id of `group_id`.
    pub fn active_panel(&self, group_id: DockGroupId) -> Option<K> {
        self.with_state(|s| s.active_panel(group_id).cloned())
    }

    /// Returns the group and the tab index of `panel_id`.
    pub fn find_panel(&self, panel_id: &K) -> Option<(DockGroupId, usize)> {
        self.with_state(|s| s.find_panel(panel_id))
    }

    /// Returns the active tab index of `group_id`.
    pub fn active_tab_index(&self, group_id: DockGroupId) -> usize {
        self.with_state(|s| s.group(group_id).map_or(0, |group| group.active))
    }

    /// Returns the ratio of `split_id`.
    pub fn split_ratio(&self, split_id: DockSplitId) -> Option<f32> {
        self.with_state(|s| s.split_ratio(split_id))
    }

    /// Whether `group_id` is folded to its spine.
    pub fn is_group_collapsed(&self, group_id: DockGroupId) -> bool {
        self.with_state(|s| s.is_group_collapsed(group_id))
    }

    /// Selects tab `index` inside `group_id`, bumping only `tab_rev`.
    pub fn select_tab(&self, group_id: DockGroupId, index: usize) -> bool {
        self.change(self.tab_rev, |s| s.select_tab(group_id, index))
    }

    /// Activates the tab owning `panel_id`, bumping only `tab_rev`.
    pub fn activate_panel(&self, panel_id: &K) -> bool {
        self.change(self.tab_rev, |s| s.activate_panel(panel_id))
    }

    /// Reorders a tab within `group_id` from `from` to `to`.
    pub fn reorder_tab(&self, group_id: DockGroupId, from: usize, to: usize) -> bool {
        self.change(self.structure_rev, |s| s.reorder_tab(group_id, from, to))
    }

    /// Adds a new unique `panel` into `target_group` at `zone`.
    pub fn add_panel(
        &self,
        target_group: DockGroupId,
        panel: DockPanel<K>,
        zone: DockZone,
    ) -> Option<DockGroupId> {
        let mut added = None;
        self.put_into(target_group, |s| {
            added = s.add_panel(target_group, panel, zone);
            added.is_some()
        });
        added
    }

    /// Moves `panel_id` into `target_group` at `zone`, removing a source group that has no more panels.
    pub fn move_panel(&self, panel_id: &K, target_group: DockGroupId, zone: DockZone) -> bool {
        self.put_into(target_group, |s| s.move_panel(panel_id, target_group, zone))
    }

    /// Lets `panel_id` and `with` change places. See [`DockTreeState::swap_panels`].
    pub fn swap_panels(&self, panel_id: &K, with: &K) -> bool {
        let Some((target, _)) = self.find_panel(with) else {
            return false;
        };
        self.put_into(target, |s| s.swap_panels(panel_id, with))
    }

    /// Gives `panel_id` the whole side of the dock at `edge`. See [`DockTreeState::move_panel_to_edge`].
    pub fn move_panel_to_edge(&self, panel_id: &K, edge: Side) -> bool {
        self.change(self.structure_rev, |s| s.move_panel_to_edge(panel_id, edge))
    }

    /// A change that puts a panel into or beside `group`, and tells when the group opens for it.
    fn put_into(&self, group: DockGroupId, f: impl FnOnce(&mut DockTreeState<K>) -> bool) -> bool {
        batch(|| {
            let was_folded = self.is_group_collapsed(group);
            let is_new = self.change(self.structure_rev, f);
            if was_folded && !self.is_group_collapsed(group) {
                bump(self.collapse_rev);
            }
            is_new
        })
    }

    /// Closes a closable panel, removing a group that has no more panels.
    pub fn close_panel(&self, panel_id: &K) -> bool {
        self.change(self.structure_rev, |s| s.close_panel(panel_id))
    }

    /// Sets the pixel constraints of `group_id`.
    pub fn set_group_constraints(&self, group_id: DockGroupId, constraints: DockSizeConstraints) -> bool {
        self.change(self.ratio_rev, |s| s.set_group_constraints(group_id, constraints))
    }

    /// Sets `split_id`'s ratio (clamped), bumping only `ratio_rev` (zero panel remounts).
    pub fn set_split_ratio(&self, split_id: DockSplitId, ratio: f32) -> bool {
        self.change(self.ratio_rev, |s| s.set_split_ratio(split_id, ratio))
    }

    /// Toggles maximized state for `group_id`, bumping only `maximize_rev` (zero sibling teardown).
    pub fn toggle_maximize(&self, group_id: DockGroupId) -> bool {
        self.change(self.maximize_rev, |s| s.toggle_maximize(group_id))
    }

    /// Folds `group_id` to its spine.
    pub fn collapse_group(&self, group_id: DockGroupId) -> bool {
        self.change(self.collapse_rev, |s| s.collapse_group(group_id))
    }

    /// Opens `group_id` with the size it had.
    pub fn uncollapse_group(&self, group_id: DockGroupId) -> bool {
        self.change(self.collapse_rev, |s| s.uncollapse_group(group_id))
    }

    /// Folds or opens a side of a split, and calls `changed` for each group that was not like that.
    pub(super) fn set_side_collapsed(
        &self,
        split_id: DockSplitId,
        side: SplitSide,
        collapsed: bool,
        mut changed: impl FnMut(DockGroupId),
    ) -> bool {
        self.change(self.collapse_rev, |s| {
            let mut is_new = false;
            s.set_side_collapsed(split_id, side, collapsed, |group| {
                is_new = true;
                changed(group);
            });
            is_new
        })
    }

    /// The panel that is on its way to another place, if any.
    pub fn drag_session(&self) -> Option<DockDragSession<K>> {
        self.drag.get()
    }

    /// The place that the panel gets that is on its way, if it is let go now.
    pub fn drop_rect(&self) -> Option<DockRect> {
        self.drag.with(|drag| {
            let drag = drag.as_ref()?;
            let viewport = self.geometry.with(|geometry| geometry.viewport);
            self.with_state(|state| drag.target?.rect(state, viewport, &drag.panel_id))
        })
    }

    /// Lifts `panel_id` for the pointer.
    pub(super) fn start_drag(&self, panel_id: K) {
        self.drag.set(Some(DockDragSession::new(panel_id, None, false)));
    }

    /// Takes the dragged panel to `at` in the coordinates of the geometry. Nobody hears of it within the same place.
    pub(super) fn drag_to(&self, at: (f32, f32)) {
        self.pointer.set(at);
        let hit = self.geometry.with_untracked(|geometry| Hit::at(geometry, at, self.center_drop.get()));
        // The pointer may still be down when the keyboard has lifted another panel.
        let is_new = |drag: &DockDragSession<K>| !drag.is_keyboard && drag.hit != Some(hit);
        if self.drag.with_untracked(|drag| drag.as_ref().is_some_and(is_new)) {
            self.drag.with_mut(|drag| {
                if let Some(drag) = drag {
                    self.with_state(|state| drag.aim(state, hit, self.center_drop.get()));
                }
            });
        }
    }

    /// Lifts `panel_id` for the keyboard and offers a first place for it. Returns `false` when there is no other place.
    pub fn start_keyboard_arrange(&self, panel_id: &K) -> bool {
        let first = self.geometry.with_untracked(|geometry| {
            self.with_state(|s| DockDropTarget::first(s, geometry, panel_id, self.center_drop.get()))
        });
        if first.is_some() {
            let panel_id = panel_id.clone();
            self.drag.set(Some(DockDragSession::new(panel_id, first, true)));
        }
        first.is_some()
    }

    /// Goes to the next place for the panel that the keyboard moves: with an arrow key, where `ArrowLeft` is the leading
    /// side, or through the groups with `Tab`, `backward` for the previous one. Beyond the last group is the edge of the
    /// dock. Returns `false` if there is none.
    pub fn step_keyboard_arrange(&self, key: &str, backward: bool) -> bool {
        let next = self.drag.with_untracked(|drag| {
            let drag = drag.as_ref().filter(|drag| drag.is_keyboard)?;
            self.geometry.with_untracked(|geometry| {
                let center = self.center_drop.get();
                self.with_state(|s| drag.target?.step(s, geometry, &drag.panel_id, key, backward, center))
            })
        });
        if next.is_some() {
            self.drag.with_mut(|drag| {
                if let Some(drag) = drag {
                    drag.target = next;
                }
            });
        }
        next.is_some()
    }

    /// Lets the panel go where the preview is. Returns what happened, or `None` when it stays where it was.
    pub fn commit_arrange(&self) -> Option<DockAction<K>> {
        let DockDragSession { panel_id: panel, target, .. } = self.drag.peek()?;
        batch(|| {
            self.drag.set(None);
            let action = match target? {
                DockDropTarget::Zone { group: target_group, zone } => self
                    .move_panel(&panel, target_group, zone)
                    .then(|| DockAction::Moved { panel: panel.clone(), target_group, zone }),
                DockDropTarget::Swap { group } => {
                    let with = self.active_panel(group)?;
                    self.swap_panels(&panel, &with).then(|| DockAction::Swapped { panel: panel.clone(), with })
                }
                DockDropTarget::Edge(edge) => self
                    .move_panel_to_edge(&panel, edge)
                    .then(|| DockAction::MovedToEdge { panel: panel.clone(), edge }),
            };
            if action.is_some() {
                self.request_focus(panel);
            }
            action
        })
    }

    /// Leaves the panel that is on its way where it was. Returns `false` if there is none.
    pub fn cancel_arrange(&self) -> bool {
        let is_dragged = self.drag.with_untracked(Option::is_some);
        if is_dragged {
            self.drag.set(None);
        }
        is_dragged
    }

    /// Asks for the focus for `panel`: for what stands for it after the next commit.
    pub(super) fn request_focus(&self, panel: K) {
        self.focus_wish.set(Some(panel));
        self.focus_requests.with_mut(|requests| *requests = requests.wrapping_add(1));
    }

    /// Ends the request.
    pub(super) fn forget_focus_request(&self) {
        let _ = self.focus_wish.try_set(None);
    }

    /// How often a node was asked to take the focus that stands for the panels that `stands_for` is true for.
    pub(super) fn focus_times(self, stands_for: impl Fn(&K) -> bool + 'static) -> impl Fn() -> u32 + 'static {
        // Its own count: the same request must not count twice, and the next one has to differ from the last.
        let heard = StoredValue::new((0, 0u32));
        move || {
            let request = self.focus_requests.get();
            let is_meant = self.focus_wish.with(|wish| wish.as_ref().is_some_and(&stands_for));
            heard.with_mut(|(last, times)| {
                if is_meant && *last != request {
                    (*last, *times) = (request, times.wrapping_add(1).max(1));
                }
                *times
            })
        }
    }
}

impl<K: AsRef<str> + Clone + Eq + 'static> DockHandle<K> {
    /// Serializes the current dock layout into a deterministic binary snapshot.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        self.with_state(DockTreeState::encode_binary)
    }
}
