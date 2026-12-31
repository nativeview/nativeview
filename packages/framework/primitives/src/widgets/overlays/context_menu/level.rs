//! Per-level roving focus, submenu coordination, and keyboard dispatch for [`super`] (`context_menu`).

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_store::ValidatedEvent;
use nativeview_view::EventCx;
#[cfg(feature = "overlays")]
use nativeview_view::NodeRef;

use crate::focus::{FocusableEntry, Orientation, RovingFocus};
#[cfg(feature = "overlays")]
use crate::hover_corridor::{CorridorConfig, HoverCorridorController};
#[cfg(feature = "overlays")]
use crate::menu::hover::Branch;

#[cfg(feature = "overlays")]
use super::corridor::PendingHover;

#[derive(Clone)]
pub(super) struct MenuEntry {
    pub id: String,
    pub disabled: bool,
    pub hidden: bool,
    pub is_inactive: Option<Callback<(), bool>>,
    pub on_activate: Callback<()>,
    pub submenu_id: Option<String>,
    pub open_submenu: Option<Callback<()>>,
}

#[derive(Clone)]
pub(super) struct MenuLevelContext {
    pub roving: LocalSignal<RovingFocus>,
    pub items: Rc<RefCell<Vec<MenuEntry>>>,
    pub open_sub: LocalSignal<Option<String>>,
    pub parent_close_sub: Option<Callback<()>>,
    #[cfg(feature = "overlays")]
    pub parent_preempt: Option<Callback<()>>,
    #[cfg(feature = "overlays")]
    pub corridor: HoverCorridorController,
    #[cfg(feature = "overlays")]
    pub pending_hover: Rc<RefCell<Option<PendingHover>>>,
    #[cfg(feature = "overlays")]
    pub commit_pending: Callback<()>,
    #[cfg(feature = "overlays")]
    pub branch: Branch,
    pub active_sub_level: Rc<RefCell<Option<(String, MenuLevelContext)>>>,
}

impl MenuLevelContext {
    pub fn new(parent: Option<&Self>, parent_close_sub: Option<Callback<()>>) -> Self {
        // Opens without a highlighted row, like a system menu; the first arrow key picks one.
        let mut roving = RovingFocus::new(Orientation::Vertical);
        roving.clear_active();
        let roving = LocalSignal::new(roving);
        let items: Rc<RefCell<Vec<MenuEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let open_sub = LocalSignal::new(None);
        let active_sub_level: Rc<RefCell<Option<(String, MenuLevelContext)>>> =
            Rc::new(RefCell::new(None));
        #[cfg(feature = "overlays")]
        let parent_preempt = parent.map(|p| {
            let p = p.clone();
            Callback::new(move |()| p.preempt_hover_ancestry())
        });
        #[cfg(not(feature = "overlays"))]
        let _ = parent;
        #[cfg(feature = "overlays")]
        let pending_hover: Rc<RefCell<Option<PendingHover>>> = Rc::new(RefCell::new(None));
        #[cfg(feature = "overlays")]
        let commit_pending = {
            let pending_cb = Rc::clone(&pending_hover);
            let active_cb = Rc::clone(&active_sub_level);
            let items_cb = Rc::clone(&items);
            Callback::new(move |()| {
                let pending = pending_cb.borrow_mut().take();
                if let Some(h) = pending {
                    if h.is_inactive() {
                        return;
                    }
                    let entry_inactive = {
                        let list = items_cb.borrow();
                        let Some(e) = list
                            .iter()
                            .find(|e| e.id == h.item_id && !e.disabled && !e.hidden)
                        else {
                            return;
                        };
                        e.is_inactive
                    };
                    if entry_inactive.is_some_and(|cb| cb.try_call(()).unwrap_or(true)) {
                        return;
                    }
                    let _ = roving.try_write(|r| {
                        let _ = r.set_active_id(&h.item_id);
                    });
                    if let Some(open_cb) = h.open_sub_on_hover {
                        let key = h.submenu_id.unwrap_or(h.item_id);
                        let old = {
                            let mut slot = active_cb.borrow_mut();
                            if slot.as_ref().is_some_and(|(cur, _)| cur != &key) {
                                slot.take()
                            } else {
                                None
                            }
                        };
                        if let Some((_, child)) = old {
                            child.leave_rows();
                        }
                        let _ = open_sub.try_set(Some(key));
                        let _ = open_cb.try_call(());
                    } else {
                        let old = active_cb.borrow_mut().take();
                        if let Some((_, child)) = old {
                            child.leave_rows();
                        }
                        if open_sub.try_with_untracked(Option::is_some).unwrap_or(false) {
                            let _ = open_sub.try_set(None);
                        }
                    }
                }
            })
        };
        Self {
            roving,
            items,
            open_sub,
            parent_close_sub,
            #[cfg(feature = "overlays")]
            parent_preempt,
            #[cfg(feature = "overlays")]
            corridor: HoverCorridorController::new(CorridorConfig::default()),
            #[cfg(feature = "overlays")]
            pending_hover,
            #[cfg(feature = "overlays")]
            commit_pending,
            #[cfg(feature = "overlays")]
            branch: Branch::default(),
            active_sub_level,
        }
    }

    pub fn sync_roving(&self) {
        let entries: Vec<FocusableEntry> = self
            .items
            .borrow()
            .iter()
            .filter(|e| !e.hidden)
            .map(|e| FocusableEntry::disabled(e.id.clone(), e.disabled))
            .collect();
        let _ = self.roving.try_write(|r| r.set_items(entries));
    }

    pub fn register_item(&self, entry: MenuEntry) {
        {
            let mut list = self.items.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|e| e.id == entry.id) {
                *existing = entry;
            } else {
                list.push(entry);
            }
        }
        self.sync_roving();
    }

    #[cfg(feature = "overlays")]
    fn evict_pending_hover(&self, item_id: &str, sub_key: Option<&str>) {
        let mut slot = self.pending_hover.borrow_mut();
        let matches = slot.as_ref().is_some_and(|h| {
            h.item_id == item_id
                || sub_key.is_some_and(|sk| h.submenu_id.as_deref() == Some(sk))
        });
        if matches {
            slot.take();
        }
    }

    /// Updates `disabled` and `hidden` flags in-place without reordering `self.items`.
    pub fn update_item_flags(&self, id: &str, disabled: bool, hidden: bool) {
        let (changed, owned_sub) = {
            let mut list = self.items.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|e| e.id == id) {
                let changed = existing.disabled != disabled || existing.hidden != hidden;
                if changed {
                    existing.disabled = disabled;
                    existing.hidden = hidden;
                }
                let sub_key = (disabled || hidden)
                    .then(|| {
                        existing
                            .submenu_id
                            .clone()
                            .or_else(|| existing.open_submenu.map(|_| existing.id.clone()))
                    })
                    .flatten();
                (changed, sub_key)
            } else {
                (false, None)
            }
        };
        #[cfg(feature = "overlays")]
        if disabled || hidden {
            self.evict_pending_hover(id, owned_sub.as_deref());
        }
        if let Some(sub_key) = owned_sub
            && self
                .open_sub
                .try_with_untracked(|cur| cur.as_deref() == Some(sub_key.as_str()))
                .unwrap_or(false)
        {
            self.close_open_sub();
        }
        if changed {
            self.sync_roving();
        }
    }

    pub fn unregister_item(&self, id: &str) {
        let owned_sub = {
            let mut list = self.items.borrow_mut();
            let sub_key = list
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| {
                    e.submenu_id
                        .clone()
                        .or_else(|| e.open_submenu.map(|_| e.id.clone()))
                });
            list.retain(|e| e.id != id);
            sub_key
        };
        #[cfg(feature = "overlays")]
        self.evict_pending_hover(id, owned_sub.as_deref());
        if let Some(sub_key) = owned_sub
            && self
                .open_sub
                .try_with_untracked(|cur| cur.as_deref() == Some(sub_key.as_str()))
                .unwrap_or(false)
        {
            self.close_open_sub();
        }
        self.sync_roving();
    }

    pub fn set_active(&self, id: &str) {
        let _ = self.roving.try_write(|r| {
            let _ = r.set_active_id(id);
        });
    }

    /// The pointer left row `id`: no row is highlighted (unless the highlight moved on already).
    pub fn clear_active_of(&self, id: &str) {
        if self.roving.try_with_untracked(|r| r.active_id() == Some(id)).unwrap_or(false) {
            self.clear_active();
        }
    }

    /// Highlights no row, whichever was.
    pub fn clear_active(&self) {
        if self.roving.try_with_untracked(|r| r.active_id().is_some()).unwrap_or(false) {
            let _ = self.roving.try_write(RovingFocus::clear_active);
        }
    }

    /// Recursively closes any open child submenu below this level and cancels hover corridors.
    pub fn close_open_sub(&self) {
        #[cfg(feature = "overlays")]
        self.clear_corridor();
        let child = self.active_sub_level.borrow_mut().take();
        if let Some((_, child)) = child {
            child.leave_rows();
        }
        if self.open_sub.try_with_untracked(Option::is_some).unwrap_or(false) {
            let _ = self.open_sub.try_set(None);
        }
    }

    /// The pointer went to a control next to the rows: no row is highlighted, no submenu open.
    pub fn leave_rows(&self) {
        self.close_open_sub();
        self.clear_active();
    }

    /// Highlights the first row, also one that is yet to mount (the keyboard opened the level).
    pub fn focus_first(&self) {
        let _ = self.roving.try_write(RovingFocus::activate_first);
    }

    /// Whether row `id` holds the keyboard focus: it is highlighted, and no row of its open
    /// submenu `child` is. The focus is always on the deepest highlighted row.
    pub fn holds_focus(&self, id: &str, child: Option<&Self>) -> bool {
        self.roving.try_with(|r| r.active_id() == Some(id)).unwrap_or(false) && !child.is_some_and(Self::is_highlighted)
    }

    /// Whether any row is highlighted.
    pub fn is_highlighted(&self) -> bool {
        self.roving.try_with(|r| r.active_id().is_some()).unwrap_or(false)
    }

    /// Returns `true` when `id` is registered, enabled, visible, and live-interactive (even
    /// before same-batch reactive flag effects flush).
    pub fn is_item_interactive(&self, id: &str) -> bool {
        let live_cb = {
            let list = self.items.borrow();
            let Some(e) = list.iter().find(|e| e.id == id && !e.disabled && !e.hidden) else {
                return false;
            };
            e.is_inactive
        };
        !live_cb.is_some_and(|cb| cb.try_call(()).unwrap_or(true))
    }

    pub fn activate_id(&self, id: &str) -> bool {
        let found = {
            let list = self.items.borrow();
            list.iter()
                .find(|e| e.id == id && !e.disabled && !e.hidden)
                .map(|e| (e.is_inactive, e.on_activate))
        };
        if let Some((live_cb, cb)) = found
            && !live_cb.is_some_and(|c| c.try_call(()).unwrap_or(true))
        {
            let _ = cb.try_call(());
            true
        } else {
            false
        }
    }

    // A hover cascade can open several levels under one browser activation. Leaving a
    // level is menu navigation: if the browser handles it, it closes the whole group.
    fn leave_deepest_submenu(&self) -> bool {
        let active = self.active_sub_level.borrow().clone();
        if let Some((sub_id, child)) = active
            && self
                .open_sub
                .try_with_untracked(|cur| cur.as_deref() == Some(sub_id.as_str()))
                .unwrap_or(false)
            && child.leave_deepest_submenu()
        {
            return true;
        }
        self.parent_close_sub.is_some_and(|close| close.try_call(()).is_some())
    }

    pub fn open_submenu_for(&self, id: &str) -> bool {
        let target = {
            let list = self.items.borrow();
            list.iter()
                .find(|e| e.id == id && !e.disabled && !e.hidden)
                .and_then(|e| {
                    e.open_submenu
                        .map(|cb| (e.is_inactive, e.submenu_id.clone(), cb))
                })
        };
        if let Some((live_cb, sub_id, cb)) = target
            && !live_cb.is_some_and(|c| c.try_call(()).unwrap_or(true))
        {
            let key = sub_id.unwrap_or_else(|| id.to_owned());
            let switching = self
                .active_sub_level
                .borrow()
                .as_ref()
                .is_some_and(|(cur_id, _)| cur_id != &key);
            if switching {
                self.close_open_sub();
            }
            let _ = self.open_sub.try_set(Some(key));
            let _ = cb.try_call(());
            let child = self.active_sub_level.borrow().clone();
            if let Some((_, child)) = child {
                child.close_open_sub();
                child.focus_first();
            }
            true
        } else {
            false
        }
    }
}

#[derive(Clone)]
pub(super) struct SubmenuContext {
    pub id: String,
    pub trigger_id: Rc<RefCell<String>>,
    pub open: LocalSignal<bool>,
    pub level: MenuLevelContext,
    #[cfg(feature = "overlays")]
    pub parent_level: Option<MenuLevelContext>,
    #[cfg(feature = "overlays")]
    pub trigger_ref: NodeRef,
    #[cfg(feature = "overlays")]
    pub trigger_rect: ReadSignal<Option<LayoutRect>>,
    #[cfg(feature = "overlays")]
    pub content_ref: NodeRef,
    #[cfg(feature = "overlays")]
    pub content_rect: ReadSignal<Option<LayoutRect>>,
}

/// Shared keyboard dispatcher for root [`super::Content`] and nested [`super::SubContent`].
///
/// The root menu closes through the host's close request. Only navigation back to
/// a parent level consumes a key, as in the dropdown menu.
pub(super) fn handle_menu_keydown(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    level: &MenuLevelContext,
    explicit_item_id: Option<&str>,
) {
    let ev = cx.event();
    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
        return;
    }
    #[cfg(feature = "overlays")]
    level.preempt_hover_ancestry();

    let is_rtl = nativeview_reactive::untrack(crate::menu::panel::is_rtl_locale);
    let repeat = ev.repeat();
    let shift = ev.shift();
    // Suppress held auto-repeat of submenu-close keys (`ArrowLeft`/`ArrowRight`, `Escape`,
    // `GoBack`) inside an open menu so holding peels at most one level and never leaks to
    // ancestors or page scroll.
    if crate::menu::panel::is_submenu_close_repeat(ev.key(), repeat, is_rtl) {
        cx.stop_propagation();
        cx.prevent_default();
        return;
    }
    if crate::menu::panel::is_submenu_close_key(ev.key(), repeat, is_rtl)
        && level.leave_deepest_submenu()
    {
        cx.stop_propagation();
        cx.prevent_default();
        return;
    }
    let (open_key, _) = crate::menu::panel::submenu_arrow_keys(is_rtl);
    match ev.key() {
        key @ ("ArrowUp" | "ArrowDown" | "Home" | "End") => {
            let key = key.to_owned();
            cx.stop_propagation();
            cx.prevent_default();
            let moved = level
                .roving
                .try_write(|r| {
                    let before = r.active_id().map(str::to_owned);
                    let _ = r.handle_key(&key);
                    before != r.active_id().map(str::to_owned)
                })
                .unwrap_or(false);
            if moved {
                level.close_open_sub();
            }
        }
        k if k == open_key => {
            // Always consume `open_key` at the current level so pressing it on a submenu leaf
            // never bubbles up to the parent level and yanks focus back to item #1, and ignore
            // auto-repeat so holding `open_key` never cascades through multiple nested submenus.
            cx.stop_propagation();
            cx.prevent_default();
            if !repeat {
                let target = explicit_item_id.map(str::to_owned).or_else(|| {
                    level
                        .roving
                        .try_with_untracked(|r| r.active_id().map(str::to_owned))
                        .ok()
                        .flatten()
                });
                if let Some(id) = target
                    && level.open_submenu_for(&id)
                    && explicit_item_id.is_some()
                {
                    level.set_active(&id);
                }
            }
        }
        k @ ("Enter" | " " | "Space") => {
            cx.stop_propagation();
            cx.prevent_default();
            let should_activate = !repeat && (k == "Enter" || !shift);
            if should_activate {
                let target = explicit_item_id.map(str::to_owned).or_else(|| {
                    level
                        .roving
                        .try_with_untracked(|r| r.active_id().map(str::to_owned))
                        .ok()
                        .flatten()
                });
                if let Some(id) = target
                    && level.is_item_interactive(&id)
                {
                    if explicit_item_id.is_some() {
                        level.set_active(&id);
                    }
                    if !level.open_submenu_for(&id) {
                        let _ = level.activate_id(&id);
                    }
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod reentrancy_tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_reactive::{Callback, FlushMode, ReactiveRuntime, create_effect};

    use super::{MenuEntry, MenuLevelContext};
    #[cfg(feature = "overlays")]
    use super::super::corridor::PendingHover;

    /// P1-1 regression: under `FlushMode::Auto`, synchronous effects triggered by closing or
    /// switching a child submenu can re-enter `MenuLevelContext` (`update_item_flags` ->
    /// `close_open_sub`). No `active_sub_level` `Ref`/`RefMut` guard may stay alive across those
    /// calls.
    #[test]
    fn flush_mode_auto_reentrant_active_sub_level_never_double_borrows() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        rt.run(|| {
            let root = MenuLevelContext::new(None, None);
            let child = MenuLevelContext::new(Some(&root), None);
            let grand = MenuLevelContext::new(Some(&child), None);
            let reenter_armed = Rc::new(Cell::new(false));
            let reenter_hits = Rc::new(Cell::new(0u32));

            let child_open_cb = {
                let root_c = root.clone();
                let child_c = child.clone();
                Callback::new(move |()| {
                    let _ = root_c
                        .active_sub_level
                        .borrow_mut()
                        .replace(("sub1".to_owned(), child_c.clone()));
                })
            };
            root.register_item(MenuEntry {
                id: "more".to_owned(),
                disabled: false,
                hidden: false,
                is_inactive: None,
                on_activate: Callback::new(|()| {}),
                submenu_id: Some("sub1".to_owned()),
                open_submenu: Some(child_open_cb),
            });
            root.register_item(MenuEntry {
                id: "leaf".to_owned(),
                disabled: false,
                hidden: false,
                is_inactive: None,
                on_activate: Callback::new(|()| {}),
                submenu_id: None,
                open_submenu: None,
            });

            let root_eff = root.clone();
            let child_eff = child.clone();
            let armed_eff = Rc::clone(&reenter_armed);
            let hits_eff = Rc::clone(&reenter_hits);
            create_effect(move || {
                let sub2 = child_eff.open_sub.get();
                if sub2.is_none() && armed_eff.replace(false) {
                    hits_eff.set(hits_eff.get() + 1);
                    // Synchronously re-enters `root.close_open_sub()` while caller is mid-stack!
                    root_eff.update_item_flags("more", true, false);
                }
            });

            let seed = || {
                root.update_item_flags("more", false, false);
                let _ = root.open_sub.try_set(Some("sub1".to_owned()));
                *root.active_sub_level.borrow_mut() = Some(("sub1".to_owned(), child.clone()));
                let _ = child.open_sub.try_set(Some("sub2".to_owned()));
                *child.active_sub_level.borrow_mut() = Some(("sub2".to_owned(), grand.clone()));
                reenter_armed.set(true);
            };

            // 1. close_open_sub
            seed();
            root.close_open_sub();

            // 2. open_submenu_for
            seed();
            assert!(root.open_submenu_for("more"));

            // 3. commit_hover (same-open re-enter)
            #[cfg(feature = "overlays")]
            {
                use crate::hover_corridor::PointerSample;
                seed();
                root.commit_hover(PendingHover {
                    item_id: "more".to_owned(),
                    submenu_id: Some("sub1".to_owned()),
                    open_sub_on_hover: Some(child_open_cb),
                    is_inactive: None,
                });

                // 4. handle_item_pointer_enter (same-open re-enter)
                seed();
                root.handle_item_pointer_enter(
                    PointerSample::mouse(10.0, 10.0, 1),
                    PendingHover {
                        item_id: "more".to_owned(),
                        submenu_id: Some("sub1".to_owned()),
                        open_sub_on_hover: Some(child_open_cb),
                        is_inactive: None,
                    },
                );

                // 5. commit_pending switching to a leaf
                seed();
                *root.pending_hover.borrow_mut() = Some(PendingHover {
                    item_id: "leaf".to_owned(),
                    submenu_id: None,
                    open_sub_on_hover: None,
                    is_inactive: None,
                });
                let _ = root.commit_pending.try_call(());
            }

            assert!(reenter_hits.get() >= 2, "synchronous re-entrant effect must have fired");
        });
    }
}

#[cfg(test)]
#[path = "keydown_tests.rs"]
mod keydown_tests;
