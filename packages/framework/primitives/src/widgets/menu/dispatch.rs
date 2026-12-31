//! Keyboard dispatch for [`MenuLevelKbd`] across root `Content`, `SubContent`, and nested
//! cascading submenus (extracted from `sub_kbd.rs` to keep every file comfortably under 650 LOC).

use nativeview_reactive::LocalSignal;

use crate::focus::notify_focus_scope;

use super::panel;
use super::sub::MenuLevel;
use super::sub_kbd::MenuLevelKbd;

impl MenuLevelKbd {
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
        let (child_id, child_level) = {
            let mut slot = self.active_child.borrow_mut();
            let Some(ref child) = *slot else {
                return false;
            };
            if !child.open.try_with_untracked(|v| *v).unwrap_or(false) {
                *slot = None;
                return false;
            }
            (child.id.clone(), child.level.clone())
        };
        if child_level
            .kbd
            .handle_active_child_key_inner(key, repeat, shift, is_rtl)
        {
            return true;
        }
        let (open_key, _) = panel::submenu_arrow_keys(is_rtl);
        if panel::is_submenu_close_key(key, repeat, is_rtl) {
            self.clear_focus_return();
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
        if panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        child_level
            .kbd
            .handle_local_key_inner(key, repeat, shift, open_key, Some(&child_id))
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
        if panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        let (open_key, _) = panel::submenu_arrow_keys(is_rtl);
        self.handle_local_key_inner(key, repeat, shift, open_key, None)
    }

    /// Dispatches a `KeyDown` inside `SubContent` (preempting hover across the full ancestry ONCE
    /// at the outer boundary, delegating to deeper open submenus first, closing & restoring parent
    /// trigger on `ArrowLeft`/`Escape`, else roving locally).
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_sub_content_key(
        &self,
        sub_open: LocalSignal<bool>,
        parent: Option<&MenuLevel>,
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
        let (open_key, _) = panel::submenu_arrow_keys(is_rtl);
        if panel::is_submenu_close_key(key, repeat, is_rtl) {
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
        if panel::is_submenu_close_repeat(key, repeat, is_rtl) {
            return true;
        }
        self.handle_local_key_inner(key, repeat, shift, open_key, Some(sub_id))
    }

    fn handle_local_key_inner(
        &self,
        key: &str,
        repeat: bool,
        shift: bool,
        open_sub_key: &str,
        sub_id: Option<&str>,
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
                let (active_id, has_place, is_cleared) = self
                    .roving
                    .try_with_untracked(|r| {
                        (
                            r.active_id().map(str::to_owned),
                            r.active_index().is_some(),
                            r.is_cleared(),
                        )
                    })
                    .unwrap_or_default();
                // Explicitly cleared by hover-back: enter and highlight the first enabled row
                // without activating it (falling back to the panel scope when all rows are disabled).
                if is_cleared && active_id.is_none() {
                    if self.focus_first().is_none()
                        && let Some(sid) = sub_id
                    {
                        notify_focus_scope(&format!("{sid}-content"));
                    }
                    return true;
                }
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
                    let (active_id, is_cleared) = self
                        .roving
                        .try_with_untracked(|r| {
                            (r.active_id().map(str::to_owned), r.is_cleared())
                        })
                        .unwrap_or_default();
                    if is_cleared && active_id.is_none() {
                        if self.focus_first().is_none()
                            && let Some(sid) = sub_id
                        {
                            notify_focus_scope(&format!("{sid}-content"));
                        }
                        return true;
                    }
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
#[path = "dispatch_tests.rs"]
mod dispatch_tests;
