//! Per-level roving keyboard navigation and cascading submenu stack ownership for
//! [`super::Content`], [`super::SubContent`], and [`super::MenuLevel`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_reactive::{Callback, LocalSignal, Signal};

use crate::focus::{FocusableEntry, Orientation, RovingFocus, notify_focus_scope};

#[derive(Clone)]
pub(super) struct SubItemEntry {
    pub id: String,
    pub disabled: bool,
    pub is_submenu: bool,
    pub on_activate: Callback<()>,
}

#[derive(Clone)]
pub(super) struct ActiveChildSub {
    pub id: String,
    pub open: LocalSignal<bool>,
    pub level: super::sub::MenuLevel,
    pub parent_trigger_id: Option<String>,
}

/// Roving keyboard focus & active-child stack owned by one [`super::sub::MenuLevel`].
#[derive(Clone)]
pub(super) struct MenuLevelKbd {
    own_open_sub: LocalSignal<Option<String>>,
    cancel_hover: Option<Callback<()>>,
    evict_pending: Option<Callback<String>>,
    parent_preempt: Option<Callback<()>>,
    /// Slot-based item list (`None` = O(1) tombstone compacted lazily on sync so bulk teardown
    /// never pays O(N^2) shifts or ID cloning).
    items: Rc<RefCell<Vec<Option<SubItemEntry>>>>,
    live_count: Rc<Cell<usize>>,
    id_positions: Rc<RefCell<HashMap<String, usize>>>,
    order_index: Rc<RefCell<Option<HashMap<String, usize>>>>,
    roving: LocalSignal<RovingFocus>,
    /// Bumped on post-mount mutations so reactive `tab_index` / active-style effects re-run
    /// lazily without rebuilding `RovingFocus` on every row of a bulk teardown.
    version: Signal<u64>,
    roving_dirty: Rc<Cell<bool>>,
    has_synced: Rc<Cell<bool>>,
    active_child: Rc<RefCell<Option<ActiveChildSub>>>,
    auto_focus_pending: Rc<Cell<bool>>,
    returning_to: Rc<Cell<Option<LocalSignal<bool>>>>,
}

impl MenuLevelKbd {
    pub fn new(
        own_open_sub: LocalSignal<Option<String>>,
        cancel_hover: Option<Callback<()>>,
        evict_pending: Option<Callback<String>>,
        parent_preempt: Option<Callback<()>>,
    ) -> Self {
        Self {
            own_open_sub,
            cancel_hover,
            evict_pending,
            parent_preempt,
            items: Rc::new(RefCell::new(Vec::new())),
            live_count: Rc::new(Cell::new(0)),
            id_positions: Rc::new(RefCell::new(HashMap::new())),
            order_index: Rc::new(RefCell::new(None)),
            roving: LocalSignal::new(RovingFocus::new(Orientation::Vertical).with_loop(true)),
            version: Signal::new(0),
            roving_dirty: Rc::new(Cell::new(false)),
            has_synced: Rc::new(Cell::new(false)),
            active_child: Rc::new(RefCell::new(None)),
            auto_focus_pending: Rc::new(Cell::new(false)),
            returning_to: Rc::new(Cell::new(None)),
        }
    }

    /// Cancels pending hover / dwell timers on this level and all open descendants.
    pub fn preempt_hover_tree(&self) {
        self.returning_to.set(None);
        if let Some(cb) = self.cancel_hover {
            let _ = cb.try_call(());
        }
        let child = self.active_child.borrow().as_ref().map(|c| c.level.clone());
        if let Some(child) = child {
            child.kbd.preempt_hover_tree();
        }
    }

    /// Walks up to the root menu level (zero `Rc` cycles via scope-owned `Callback`) and cancels
    /// pending hover / dwell timers across the entire active menu ancestry and descendants ONCE.
    pub fn preempt_hover_ancestry(&self) {
        if self.parent_preempt.and_then(|p| p.try_call(())).is_none() {
            self.preempt_hover_tree();
        }
    }

    #[inline]
    fn bump_version_if_synced(&self) {
        if self.has_synced.get()
            && let Ok(cur) = self.version.try_peek()
        {
            let _ = self.version.try_set(cur.wrapping_add(1));
        }
    }

    fn rebuild_positions_locked(
        items: &[Option<SubItemEntry>],
        positions: &mut HashMap<String, usize>,
    ) {
        positions.clear();
        for (idx, slot) in items.iter().enumerate() {
            if let Some(entry) = slot {
                positions.insert(entry.id.clone(), idx);
            }
        }
    }

    fn ensure_roving_synced(&self) {
        if !self.roving_dirty.replace(false) {
            return;
        }
        let mut items = self.items.borrow_mut();
        if self.live_count.get() == 0 {
            items.clear();
            self.id_positions.borrow_mut().clear();
            self.has_synced.set(false);
            drop(items);
            let _ = self.roving.try_write(|r| r.set_items(Vec::new()));
            return;
        }
        let mut positions_dirty = false;
        if items.len() != self.live_count.get() {
            items.retain(Option::is_some);
            positions_dirty = true;
        }
        if let Some(ref map) = *self.order_index.borrow() {
            items.sort_by_key(|slot| {
                slot.as_ref()
                    .and_then(|e| map.get(&e.id).copied())
                    .unwrap_or(usize::MAX)
            });
            positions_dirty = true;
        }
        if positions_dirty {
            Self::rebuild_positions_locked(&items, &mut self.id_positions.borrow_mut());
        }
        self.has_synced.set(true);
        let entries: Vec<FocusableEntry> = items
            .iter()
            .filter_map(|s| s.as_ref())
            .map(|e| FocusableEntry::disabled(e.id.clone(), e.disabled))
            .collect();
        drop(items);
        let focused = self
            .roving
            .try_write(|r| {
                r.set_items(entries);
                if r.active_index().is_none() {
                    r.activate_first();
                }
                r.active_id().map(str::to_owned)
            })
            .ok()
            .flatten();
        if self.auto_focus_pending.get()
            && let Some(ref fid) = focused
        {
            self.auto_focus_pending.set(false);
            notify_focus_scope(fid);
        }
    }

    /// Reconciles item traversal order against the live ordered model IDs in a single pass
    /// (building an `O(1)` lookup map once per revision) while preserving the active stable ID.
    pub fn sync_order(&self, ordered_ids: &[String]) {
        let map: HashMap<String, usize> = ordered_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect();
        *self.order_index.borrow_mut() = Some(map);
        self.roving_dirty.set(true);
        self.bump_version_if_synced();
    }

    pub fn register_item(
        &self,
        id: String,
        disabled: bool,
        is_submenu: bool,
        on_activate: Callback<()>,
    ) {
        let notify_id = if !disabled && self.auto_focus_pending.get() && !self.has_synced.get() {
            self.auto_focus_pending.set(false);
            Some(id.clone())
        } else {
            None
        };
        {
            let mut items = self.items.borrow_mut();
            let mut positions = self.id_positions.borrow_mut();
            if let Some(&idx) = positions.get(&id)
                && let Some(Some(existing)) = items.get_mut(idx)
            {
                existing.disabled = disabled;
                existing.is_submenu = is_submenu;
                existing.on_activate = on_activate;
            } else {
                let idx = items.len();
                positions.insert(id.clone(), idx);
                items.push(Some(SubItemEntry {
                    id,
                    disabled,
                    is_submenu,
                    on_activate,
                }));
                self.live_count.set(self.live_count.get() + 1);
            }
        }
        if let Some(fid) = notify_id {
            notify_focus_scope(&fid);
        }
        self.roving_dirty.set(true);
        self.bump_version_if_synced();
    }

    pub fn set_item_disabled(&self, id: &str, disabled: bool) {
        {
            let mut items = self.items.borrow_mut();
            let Some(&idx) = self.id_positions.borrow().get(id) else {
                return;
            };
            let Some(Some(existing)) = items.get_mut(idx) else {
                return;
            };
            if existing.disabled == disabled {
                return;
            }
            existing.disabled = disabled;
        }
        if disabled {
            if let Some(cb) = self.evict_pending {
                let _ = cb.try_call(id.to_owned());
            }
            if self.active_child_matches_trigger(id) {
                self.close_active_child();
            }
        }
        self.roving_dirty.set(true);
        self.bump_version_if_synced();
    }

    /// Returns `true` when `id` is registered on this level and currently disabled.
    pub fn is_item_disabled(&self, id: &str) -> bool {
        let positions = self.id_positions.borrow();
        let Some(&idx) = positions.get(id) else {
            return false;
        };
        self.items
            .borrow()
            .get(idx)
            .and_then(|s| s.as_ref())
            .is_some_and(|e| e.disabled)
    }

    pub fn unregister_item(&self, id: &str) {
        let now_empty = {
            let mut positions = self.id_positions.borrow_mut();
            let Some(idx) = positions.remove(id) else {
                return;
            };
            let mut items = self.items.borrow_mut();
            if let Some(slot) = items.get_mut(idx)
                && slot.take().is_some()
            {
                self.live_count.set(self.live_count.get().saturating_sub(1));
            }
            let empty = self.live_count.get() == 0;
            if empty {
                items.clear();
                positions.clear();
            }
            empty
        };
        if let Some(cb) = self.evict_pending {
            let _ = cb.try_call(id.to_owned());
        }
        if self.active_child_matches_trigger(id) {
            self.close_active_child();
        }
        if now_empty {
            self.has_synced.set(false);
            self.roving_dirty.set(false);
            let _ = self.roving.try_write(|r| r.set_items(Vec::new()));
        } else {
            self.roving_dirty.set(true);
            self.bump_version_if_synced();
        }
    }

    #[inline]
    fn active_child_matches_trigger(&self, id: &str) -> bool {
        self.active_child
            .borrow()
            .as_ref()
            .is_some_and(|c| c.parent_trigger_id.as_deref() == Some(id))
    }

    pub fn focus_first(&self) -> Option<String> {
        self.ensure_roving_synced();
        let id = self
            .roving
            .try_write(|r| {
                r.activate_first();
                r.active_id().map(str::to_owned)
            })
            .ok()
            .flatten();
        if let Some(ref fid) = id {
            self.auto_focus_pending.set(false);
            notify_focus_scope(fid);
        } else {
            self.auto_focus_pending.set(true);
        }
        id
    }

    /// Recursively closes any currently open child submenu below this level (canceling ancestry
    /// hover ONCE at the outer boundary).
    pub fn close_active_child(&self) {
        self.preempt_hover_ancestry();
        self.close_active_child_inner();
    }

    /// Closes any nested descendant submenu inside `sub_id`, clears the child's highlight, and
    /// restores focus/roving highlight to `sub_id`'s trigger.
    pub fn close_active_child_descendants(&self, sub_id: &str) {
        let child = {
            let slot = self.active_child.borrow();
            slot.as_ref()
                .filter(|c| c.id == sub_id)
                .map(|c| (c.level.clone(), c.parent_trigger_id.clone()))
        };
        if let Some((child_lvl, trig_id)) = child {
            child_lvl.kbd.close_active_child();
            child_lvl.kbd.ensure_roving_synced();
            let _ = child_lvl.kbd.roving.try_write(RovingFocus::clear_active);
            if let Some(ref trig) = trig_id {
                self.set_active_id(trig);
                notify_focus_scope(trig);
            }
        }
    }

    fn close_active_child_inner(&self) {
        let taken = self.active_child.borrow_mut().take();
        let Some(child) = taken else {
            return;
        };
        child.level.kbd.close_active_child_inner();
        let _ = child.open.try_set(false);
        if self
            .own_open_sub
            .try_with_untracked(|v| v.as_deref() == Some(child.id.as_str()))
            .unwrap_or(false)
        {
            let _ = self.own_open_sub.try_set(None);
        }
    }

    pub fn set_active_id(&self, id: &str) {
        self.preempt_hover_ancestry();
        self.ensure_roving_synced();
        let _ = self.roving.try_write(|r| {
            let _ = r.set_active_id(id);
        });
        if self.has_other_child(id) {
            self.close_active_child_inner();
        }
    }

    /// A sibling took over while this panel was open. The host can return focus
    /// to its trigger with either input modality when the old panel unmounts.
    pub fn expect_focus_return(&self, panel: LocalSignal<bool>) {
        self.returning_to.set(Some(panel));
    }

    pub fn focus_trigger(&self, panel: LocalSignal<bool>, id: &str) {
        if self.returning_to.take() == Some(panel) && self.has_other_child(id) {
            return;
        }
        self.set_active_id(id);
    }

    fn has_other_child(&self, id: &str) -> bool {
        self.active_child
            .borrow()
            .as_ref()
            .is_some_and(|c| c.parent_trigger_id.as_deref() != Some(id))
    }

    pub fn is_active_id(&self, id: &str) -> bool {
        let _ = self.version.try_read();
        self.ensure_roving_synced();
        self.roving
            .try_with(|r| r.active_id() == Some(id))
            .unwrap_or(false)
    }

    pub fn tab_index_for(&self, id: &str) -> i16 {
        let _ = self.version.try_read();
        self.ensure_roving_synced();
        self.roving
            .try_with(|r| r.tab_index_for_id(id) as i16)
            .unwrap_or(-1)
    }

    pub fn set_active_child(&self, child: Option<ActiveChildSub>) {
        *self.active_child.borrow_mut() = child;
    }

    pub fn clear_active_child_if(&self, sub_id: &str) {
        let mut slot = self.active_child.borrow_mut();
        if slot.as_ref().is_some_and(|c| c.id == sub_id) {
            *slot = None;
        }
    }

    /// Dispatches a keyboard key to the deepest active submenu below this level.
    pub fn handle_active_child_key(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        is_rtl: bool,
    ) -> bool {
        self.preempt_hover_ancestry();
        self.handle_active_child_key_inner(key, repeat, shift, is_rtl)
    }

    fn handle_active_child_key_inner(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        is_rtl: bool,
    ) -> bool {
        let child_level = {
            let mut slot = self.active_child.borrow_mut();
            let Some(ref child) = *slot else {
                return false;
            };
            if !child.open.try_with_untracked(|v| *v).unwrap_or(false) {
                *slot = None;
                return false;
            }
            child.level.clone()
        };
        if child_level
            .kbd
            .handle_active_child_key_inner(key, repeat, shift, is_rtl)
        {
            return true;
        }
        let (open_key, _) = super::panel::submenu_arrow_keys(is_rtl);
        if super::panel::is_submenu_close_key(key, repeat, is_rtl) {
            let taken = self.active_child.borrow_mut().take();
            if let Some(child) = taken {
                let _ = child.open.try_set(false);
                if self
                    .own_open_sub
                    .try_with_untracked(|v| v.as_deref() == Some(child.id.as_str()))
                    .unwrap_or(false)
                {
                    let _ = self.own_open_sub.try_set(None);
                }
                if let Some(ref trig) = child.parent_trigger_id {
                    notify_focus_scope(trig);
                }
            }
            return true;
        }
        if super::panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        child_level
            .kbd
            .handle_local_key_inner(key, repeat, shift, open_key)
    }

    /// Dispatches a `KeyDown` inside root [`super::Content`] or styled `DropdownMenu`.
    pub fn dispatch_root_content_key(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        is_rtl: bool,
    ) -> bool {
        self.preempt_hover_ancestry();
        if self.handle_active_child_key_inner(key, repeat, shift, is_rtl) {
            return true;
        }
        if super::panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        let (open_key, _) = super::panel::submenu_arrow_keys(is_rtl);
        self.handle_local_key_inner(key, repeat, shift, open_key)
    }

    /// Dispatches a `KeyDown` inside `SubContent` (preempting hover across the full ancestry ONCE
    /// at the outer boundary, delegating to deeper open submenus first, closing & restoring parent
    /// trigger on `ArrowLeft`/`Escape`, else roving locally).
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_sub_content_key(
        &self,
        sub_open: LocalSignal<bool>,
        parent: Option<&super::sub::MenuLevel>,
        sub_id: &str,
        trig_restore: Option<&str>,
        key: &str,
        repeat: bool,
        shift: bool,
        is_rtl: bool,
    ) -> bool {
        self.preempt_hover_ancestry();
        if self.handle_active_child_key_inner(key, repeat, shift, is_rtl) {
            return true;
        }
        let (open_key, _) = super::panel::submenu_arrow_keys(is_rtl);
        if super::panel::is_submenu_close_key(key, repeat, is_rtl) {
            let _ = sub_open.try_set(false);
            if let Some(pl) = parent {
                pl.kbd.clear_active_child_if(sub_id);
                if pl
                    .open_sub
                    .try_with_untracked(|v| v.as_deref() == Some(sub_id))
                    .unwrap_or(false)
                {
                    let _ = pl.open_sub.try_set(None);
                }
            }
            if let Some(trig) = trig_restore {
                notify_focus_scope(trig);
            }
            return true;
        }
        if super::panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        self.handle_local_key_inner(key, repeat, shift, open_key)
    }

    fn handle_local_key_inner(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        open_sub_key: &str,
    ) -> bool {
        self.ensure_roving_synced();
        match key {
            "ArrowDown" | "ArrowUp" | "Home" | "End" => {
                let next_id = self
                    .roving
                    .try_write(|r| {
                        r.handle_key(key);
                        r.active_id().map(str::to_owned)
                    })
                    .ok()
                    .flatten();
                if let Some(ref fid) = next_id {
                    notify_focus_scope(fid);
                }
                true
            }
            k @ ("Enter" | " " | "Space") => {
                if repeat || (k != "Enter" && shift) {
                    return true;
                }
                let (active_id, has_place) = self
                    .roving
                    .try_with_untracked(|r| {
                        (r.active_id().map(str::to_owned), r.active_index().is_some())
                    })
                    .unwrap_or_default();
                // An item that was disabled just now still has its place. Then no other one is meant.
                let active_id = active_id.or_else(|| {
                    if has_place {
                        return None;
                    }
                    self.items
                        .borrow()
                        .iter()
                        .filter_map(|s| s.as_ref())
                        .find(|e| !e.disabled)
                        .map(|e| e.id.clone())
                });
                let cb = active_id.and_then(|aid| {
                    let idx = *self.id_positions.borrow().get(&aid)?;
                    let items = self.items.borrow();
                    items
                        .get(idx)
                        .and_then(|s| s.as_ref())
                        .filter(|e| !e.disabled)
                        .map(|e| e.on_activate)
                });
                if let Some(cb) = cb {
                    let _ = cb.try_call(());
                }
                true
            }
            k if k == open_sub_key => {
                // Consume `open_sub_key` at the active menu level even on a leaf or disabled
                // trigger so it never falls through to a parent level or leaks to ancestors, and
                // suppress auto-repeat so holding `open_sub_key` never cascades nested submenus.
                if !repeat {
                    let active_id = self
                        .roving
                        .try_with_untracked(|r| r.active_id().map(str::to_owned))
                        .ok()
                        .flatten();
                    let cb = active_id.and_then(|aid| {
                        let idx = *self.id_positions.borrow().get(&aid)?;
                        let items = self.items.borrow();
                        items
                            .get(idx)
                            .and_then(|s| s.as_ref())
                            .filter(|e| !e.disabled && e.is_submenu)
                            .map(|e| e.on_activate)
                    });
                    if let Some(cb) = cb {
                        let _ = cb.try_call(());
                    }
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "kbd_tests.rs"]
mod tests;
