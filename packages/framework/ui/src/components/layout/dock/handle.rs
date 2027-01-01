//! Reactive controller of a dock ([`DockHandle`], [`use_dock_state`]).

use nativeview_codec::CodecError;
use nativeview_reactive::{LocalSignal, Signal, StoredValue, batch};

use super::config::DockSizeConstraints;
use super::drag::{DockDragSession, DockDropTarget};
use super::layout::{DockLayoutGeometry, DockViewport};
use super::node::{DockAction, DockGroupId, DockPanel, DockSide, DockSplitId, DockZone};
use super::state::DockTreeState;

/// What takes the focus when what had it is gone.
#[derive(Clone, PartialEq)]
pub(super) enum DockFocus<K> {
    /// The tab, or the title, of a panel.
    Panel(K),
    /// The spine of a group.
    Spine(DockGroupId),
}

/// Copyable reactive handle owning a [`DockTreeState<K>`] with one revision signal per kind of change, for one
/// [`super::DockLayout`]. No change mounts a panel again that stays in the dock.
pub struct DockHandle<K: Clone + Eq + 'static> {
    state: StoredValue<DockTreeState<K>>,
    /// Always belongs to `state`.
    pub(super) geometry: LocalSignal<DockLayoutGeometry>,
    pub(super) drag: LocalSignal<Option<DockDragSession<K>>>,
    /// The last request for the focus, and how many there were.
    pub(super) focus: LocalSignal<(Option<DockFocus<K>>, u32)>,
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
        focus: LocalSignal::new((None, 0)),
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

    fn solve(&self) {
        self.geometry.with_mut(|geometry| self.state.with(|state| geometry.solve(state)));
    }

    pub(super) fn set_viewport(&self, viewport: DockViewport) {
        self.geometry.with_mut(|geometry| {
            geometry.resize(viewport);
            self.state.with(|state| geometry.solve(state));
        });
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

    /// Replaces the entire layout tree cleanly (e.g. after [`DockTreeState::decode_binary`]).
    pub fn replace_layout(&self, next: DockTreeState<K>) {
        self.cancel_arrange();
        self.change(self.structure_rev, |state| {
            *state = next;
            true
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
        self.change(self.structure_rev, |s| {
            added = s.add_panel(target_group, panel, zone);
            added.is_some()
        });
        added
    }

    /// Moves `panel_id` into `target_group` at `zone`, removing a source group that has no more panels.
    pub fn move_panel(&self, panel_id: &K, target_group: DockGroupId, zone: DockZone) -> bool {
        self.change(self.structure_rev, |s| s.move_panel(panel_id, target_group, zone))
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
        side: DockSide,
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

    /// Lifts `panel_id` for the pointer.
    pub(super) fn start_drag(&self, panel_id: K) {
        self.drag.set(Some(DockDragSession { panel_id, target: None, is_keyboard: false, hit: None }));
    }

    /// Takes the dragged panel to `(x, y)` in the coordinates of the geometry. Within the same zone nothing changes.
    pub(super) fn drag_to(&self, x: f32, y: f32) {
        let next = self.drag.with_untracked(|drag| {
            let drag = drag.as_ref()?;
            self.geometry.with_untracked(|geometry| {
                let hit = geometry.hit_test(x, y);
                (hit != drag.hit).then(|| {
                    let (group, zone) = hit?;
                    self.with_state(|s| DockDropTarget::of(s, geometry, &drag.panel_id, group, zone))
                })
                .map(|target| (hit, target))
            })
        });
        if let Some((hit, target)) = next {
            self.drag.with_mut(|drag| {
                if let Some(drag) = drag {
                    (drag.hit, drag.target) = (hit, target);
                }
            });
        }
    }

    /// Lifts `panel_id` for the keyboard and offers a first place for it. Returns `false` when there is no other place.
    pub fn start_keyboard_arrange(&self, panel_id: &K) -> bool {
        let first = self.geometry.with_untracked(|geometry| {
            self.with_state(|s| DockDropTarget::first(s, geometry, panel_id))
        });
        if first.is_some() {
            let panel_id = panel_id.clone();
            let session = DockDragSession { panel_id, target: first, is_keyboard: true, hit: None };
            self.drag.set(Some(session));
        }
        first.is_some()
    }

    /// Goes to the next place for the panel that the keyboard moves: with an arrow key, where `ArrowLeft` is the leading
    /// side, or through the groups with `Tab`, `backward` for the previous one. Returns `false` if there is none.
    pub fn step_keyboard_arrange(&self, key: &str, backward: bool) -> bool {
        let next = self.drag.with_untracked(|drag| {
            let drag = drag.as_ref().filter(|drag| drag.is_keyboard)?;
            self.geometry.with_untracked(|geometry| {
                self.with_state(|s| drag.target?.step(s, geometry, &drag.panel_id, key, backward))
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
            let DockDropTarget { group: target_group, zone, .. } = target?;
            self.move_panel(&panel, target_group, zone).then(|| {
                self.request_focus(DockFocus::Panel(panel.clone()));
                DockAction::Moved { panel, target_group, zone }
            })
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

    pub(super) fn request_focus(&self, target: DockFocus<K>) {
        self.focus.with_mut(|(at, times)| {
            *at = Some(target);
            *times = times.wrapping_add(1).max(1);
        });
    }

    /// How often `target` has been asked to take the focus, or 0 when something else has.
    pub(super) fn focus_times(&self, target: &DockFocus<K>) -> u32 {
        self.focus.with(|(at, times)| if at.as_ref() == Some(target) { *times } else { 0 })
    }

    /// The focus has arrived. What mounts later must not take it.
    pub(super) fn focus_arrived(&self) {
        if self.focus.with_untracked(|(at, _)| at.is_some()) {
            self.focus.with_mut(|(at, _)| *at = None);
        }
    }
}

impl<K: AsRef<str> + Clone + Eq + 'static> DockHandle<K> {
    /// Serializes the current dock layout into a deterministic binary snapshot.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        self.with_state(DockTreeState::encode_binary)
    }
}
