//! Reactive context handles ([`PinInputContext`], [`PinInputSlotContext`]) and hooks
//! ([`use_pin_input`], [`use_pin_input_slot`]) for the headless [`super`] PinInput primitive.

use std::collections::VecDeque;

use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    batch, try_use_context, untrack, Callback, CopyProp, LocalSignal, ReadSignal, StoredValue,
};
use nativeview_store::ValidatedEvent;
use nativeview_view::NodeRef;

use crate::focus::notify_focus_scope;

use super::state::{hit_test_slot, single_inserted_char, PinInputState, PinInputStatus};

const MAX_PENDING_KEY_ECHOES: usize = 8;

/// Reactive state and imperative control handle for an enclosing [`Root`](super::Root) PinInput.
///
/// Retrieve via [`use_pin_input`].
#[derive(Clone, Copy)]
pub struct PinInputContext {
    pub(super) state: LocalSignal<PinInputState>,
    pub(super) value_gen: LocalSignal<u32>,
    pub(super) change_rev: LocalSignal<u32>,
    pub(super) last_direction: LocalSignal<i8>,
    pub(super) focused: LocalSignal<bool>,
    pub(super) focus_requested: LocalSignal<bool>,
    pub(super) focus_seq: LocalSignal<u32>,
    pub(super) pending_reentrant_focus: StoredValue<bool>,
    pub(super) pointer_down_hit: StoredValue<bool>,
    pub(super) select_all_armed: StoredValue<bool>,
    pub(super) is_rtl: LocalSignal<bool>,
    pub(super) input_id: StoredValue<String>,
    pub(super) input_ref: NodeRef,
    pub(super) input_rect: ReadSignal<Option<LayoutRect>>,
    pub(super) slot_rects: StoredValue<Vec<Option<ReadSignal<Option<LayoutRect>>>>>,
    pub(super) length: usize,
    pub(super) mask: bool,
    pub(super) disabled: CopyProp<bool>,
    pub(super) read_only: CopyProp<bool>,
    pub(super) status: CopyProp<PinInputStatus>,
    pub(super) invalid: CopyProp<bool>,
    pub(super) on_change: Option<Callback<String>>,
    pub(super) on_complete: Option<Callback<String>>,
    pub(super) on_focus: Option<Callback<()>>,
    pub(super) on_blur: Option<Callback<()>>,
    pub(super) last_completed: StoredValue<Option<String>>,
    pub(super) pending_key_deletes: StoredValue<VecDeque<String>>,
}

impl PinInputContext {
    /// Total number of slots in this PIN / OTP input.
    #[inline]
    #[must_use]
    pub fn length(&self) -> usize {
        self.length
    }

    /// Concatenated value of all filled slots (subscribes reactively).
    #[must_use]
    pub fn value(&self) -> String {
        self.state.with(PinInputState::value)
    }

    /// Character currently stored at `index`, if any (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn slot(&self, index: usize) -> Option<char> {
        self.state.with(|s| s.slot(index))
    }

    /// Index of the currently active slot (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn active_index(&self) -> usize {
        self.state.with(PinInputState::active_index)
    }

    /// Returns `true` while the backing native text input holds focus (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn focused(&self) -> bool {
        self.focused.get()
    }

    /// Returns `true` when every slot is filled (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.state.with(PinInputState::is_complete)
    }

    /// Returns `true` when the input is disabled (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn disabled(&self) -> bool {
        self.disabled.get()
    }

    /// Returns `true` when the input is read-only (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn read_only(&self) -> bool {
        self.read_only.get()
    }

    /// Returns `true` when entered characters are masked.
    #[inline]
    #[must_use]
    pub fn mask(&self) -> bool {
        self.mask
    }

    /// Current validation / verification [`PinInputStatus`] (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn status(&self) -> PinInputStatus {
        self.status.get()
    }

    /// Returns `true` when `invalid` is set or `status == PinInputStatus::Error`
    /// (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_invalid(&self) -> bool {
        self.invalid.get() || self.status.get() == PinInputStatus::Error
    }

    /// Returns `true` when the input is focused and `active_index` falls in `start..end`
    /// (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_group_active(&self, start: usize, end: usize) -> bool {
        self.focused.get() && self.state.with(|s| s.is_group_active(start, end))
    }

    /// Returns `true` when every slot in `start..end` is filled (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_group_filled(&self, start: usize, end: usize) -> bool {
        self.state.with(|s| s.is_group_filled(start, end))
    }

    /// Monotonically wrapping revision counter incremented on every slot value change
    /// (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn change_rev(&self) -> u32 {
        self.change_rev.get()
    }

    /// Direction of the most recent slot mutation (`+1` on insert/advance, `-1` on
    /// backspace/delete/clear, `0` before any edit; subscribes reactively).
    #[inline]
    #[must_use]
    pub fn last_direction(&self) -> i8 {
        self.last_direction.get()
    }

    /// Imperatively clears all slots, resets `active_index` to `0`, syncs the backing native
    /// input, and notifies `on_value_change` if any slot was previously filled.
    pub fn clear(&self) {
        self.reset_input_transient();
        let changed = batch(|| {
            if untrack(|| !self.state.with(PinInputState::is_empty)) { self.last_direction.set(-1); }
            let changed = self.state.with_mut(PinInputState::clear);
            self.bump_gen();
            if changed { self.change_rev.with_mut(|r| *r = r.wrapping_add(1)); }
            changed
        });
        if changed { self.emit_value_callbacks(); } else { self.last_completed.set(None); }
    }

    /// Imperatively replaces all slots with filtered characters from `text`, syncs the backing
    /// native input, and notifies `on_value_change` / `on_complete` if any slot changed.
    pub fn set_value(&self, text: &str) {
        self.reset_input_transient();
        let changed = batch(|| {
            let (will_change, prev_len, next_len) = untrack(|| {
                self.state.with(|s| { let (c, n) = s.preview_set_value(text); (c, s.filled_count(), n) })
            });
            if will_change {
                self.last_direction.set(if next_len < prev_len || next_len == 0 { -1 } else { 1 });
            }
            let changed = self.state.with_mut(|s| s.set_value(text));
            self.bump_gen();
            if changed { self.change_rev.with_mut(|r| *r = r.wrapping_add(1)); }
            changed
        });
        if changed { self.emit_value_callbacks(); }
    }

    /// Moves active slot selection to `index` and requests focus on the backing native input
    /// (no-op when disabled).
    pub fn focus_slot(&self, index: usize) {
        if untrack(|| self.disabled.get()) { return; }
        self.reset_input_transient();
        self.state.with_mut(|s| s.focus(index));
        self.request_focus();
    }

    /// Requests focus on the backing native input via `Interaction::autofocus` and notifies the
    /// active focus scope (no-op when disabled).
    pub fn request_focus(&self) {
        if untrack(|| self.disabled.get()) {
            return;
        }
        self.notify_scope();
        batch(|| {
            self.focus_seq.with_mut(|seq| *seq = seq.wrapping_add(1));
            self.focus_requested.set(true);
        });
    }

    pub(super) fn notify_scope(&self) {
        self.input_id.with(|id| notify_focus_scope(id));
    }

    pub(super) fn bump_gen(&self) {
        self.value_gen.with_mut(|g| *g = g.wrapping_add(1));
    }

    pub(super) fn clear_pending_deletes(&self) {
        self.pending_key_deletes.with_mut(VecDeque::clear);
    }

    pub(super) fn arm_select_all(&self, armed: bool) {
        self.select_all_armed.set(armed);
    }

    fn take_select_all(&self) -> bool {
        self.select_all_armed.with_mut(|v| core::mem::replace(v, false))
    }

    pub(super) fn reset_input_transient(&self) {
        self.clear_pending_deletes();
        self.select_all_armed.set(false);
    }

    pub(super) fn register_slot_rect(&self, index: usize, rect: ReadSignal<Option<LayoutRect>>) {
        let _ = self.slot_rects.try_write(|rects| {
            if let Some(slot) = rects.get_mut(index) {
                *slot = Some(rect);
            }
        });
    }

    pub(super) fn unregister_slot_rect(&self, index: usize, rect: ReadSignal<Option<LayoutRect>>) {
        let _ = self.slot_rects.try_write(|rects| {
            if let Some(slot) = rects.get_mut(index)
                && *slot == Some(rect)
            {
                *slot = None;
            }
        });
    }

    fn resolve_pointer_point(&self, ev: &ValidatedEvent<'_>) -> Option<(f32, f32)> {
        if let (Some(nx), Some(ny), Some(rect)) = (
            ev.target_norm_x(),
            ev.target_norm_y(),
            untrack(|| self.input_rect.try_read().ok().flatten()),
        ) && nx.is_finite()
            && ny.is_finite()
            && rect.is_finite_non_empty()
        {
            return Some((rect.x + nx * rect.width, rect.y + ny * rect.height));
        }
        let (x, y) = (ev.x(), ev.y());
        (x.is_finite() && y.is_finite()).then_some((x, y))
    }

    fn hit_test_registered_slots(&self, x: f32, y: f32) -> Option<usize> {
        self.slot_rects.with(|slots| {
            if slots.len() <= 16 {
                let mut buf = [None; 16];
                for (dst, sig) in buf.iter_mut().zip(slots.iter()) {
                    *dst = sig.and_then(|s| untrack(|| s.try_read().ok().flatten()));
                }
                hit_test_slot(&buf[..slots.len()], x, y)
            } else {
                let rects: Vec<Option<LayoutRect>> = slots
                    .iter()
                    .map(|sig| sig.and_then(|s| untrack(|| s.try_read().ok().flatten())))
                    .collect();
                hit_test_slot(&rects, x, y)
            }
        })
    }

    pub(super) fn handle_input_pointer(&self, ev: &ValidatedEvent<'_>) {
        if untrack(|| self.disabled.get()) { return; }
        self.reset_input_transient();
        self.pointer_down_hit.set(true);
        if let Some((x, y)) = self.resolve_pointer_point(ev)
            && let Some(hit_idx) = self.hit_test_registered_slots(x, y)
        {
            self.state.with_mut(|s| s.focus_pointer(hit_idx));
        }
        self.mark_focused();
    }

    pub(super) fn handle_input_press(&self, ev: &ValidatedEvent<'_>) {
        if untrack(|| self.disabled.get()) { return; }
        let had_down = self.pointer_down_hit.with_mut(|v| std::mem::replace(v, false));
        if had_down || (ev.target_norm_x().is_none() && ev.x() == 0.0 && ev.y() == 0.0) {
            self.mark_focused();
            return;
        }
        self.handle_input_pointer(ev);
        self.pointer_down_hit.set(false);
    }

    fn record_key_delete(&self, pre_value: String) {
        if pre_value.is_empty() {
            return;
        }
        self.pending_key_deletes.with_mut(|q| {
            if q.len() >= MAX_PENDING_KEY_ECHOES {
                q.pop_front();
            }
            q.push_back(pre_value);
        });
    }

    fn consume_matching_key_delete(&self, next_text: &str) -> bool {
        let mut matched = false;
        self.pending_key_deletes.with_mut(|q| {
            if let Some(pre) = q.front()
                && single_inserted_char(next_text, pre).is_some()
            {
                q.pop_front();
                matched = true;
            } else {
                q.clear();
            }
        });
        matched
    }

    fn set_focused_true(&self) {
        let was = untrack(|| self.focused.get());
        if !was {
            self.focused.set(true);
            if let Some(cb) = self.on_focus {
                let _ = cb.try_call(());
            }
        }
    }

    pub(super) fn on_input_focus(&self) {
        let synthetic = self
            .pending_reentrant_focus
            .with_mut(|flag| core::mem::replace(flag, false));
        if synthetic {
            self.set_focused_true();
        } else {
            self.mark_focused();
        }
    }

    pub(super) fn mark_focused(&self) {
        self.focus_requested.set_if_changed(false);
        self.set_focused_true();
    }

    pub(super) fn mark_blurred(&self) {
        self.reset_input_transient();
        self.pending_reentrant_focus.set(false);
        self.focus_requested.set_if_changed(false);
        let was = untrack(|| self.focused.get());
        if was {
            self.focused.set(false);
            if let Some(cb) = self.on_blur {
                let _ = cb.try_call(());
            }
        }
    }

    fn emit_value_callbacks(&self) {
        let (val, complete) = untrack(|| self.state.with(|s| (s.value(), s.is_complete())));
        if let Some(cb) = self.on_change {
            let _ = cb.try_call(val.clone());
        }
        if complete {
            let is_new = self
                .last_completed
                .with(|prev| prev.as_deref() != Some(val.as_str()));
            if is_new {
                self.last_completed.set(Some(val.clone()));
                if let Some(cb) = self.on_complete {
                    let _ = cb.try_call(val);
                }
            }
        } else {
            self.last_completed.set(None);
        }
    }

    /// Synchronizes an external controlled `value` prop into `state` without echoing callbacks.
    pub(super) fn sync_external_value(&self, ext: &str) {
        if untrack(|| self.state.with(|s| s.value_matches_filtered(ext))) {
            return;
        }
        self.reset_input_transient();
        batch(|| {
            let (will_change, prev_len, next_len) = untrack(|| {
                self.state.with(|s| {
                    let (c, n) = s.preview_set_value(ext);
                    (c, s.filled_count(), n)
                })
            });
            if will_change {
                let dir = if next_len < prev_len || next_len == 0 {
                    -1
                } else {
                    1
                };
                self.last_direction.set(dir);
            }
            let changed = self.state.with_mut(|s| s.set_value(ext));
            self.bump_gen();
            if changed {
                let (val, complete) =
                    untrack(|| self.state.with(|s| (s.value(), s.is_complete())));
                self.change_rev.with_mut(|r| *r = r.wrapping_add(1));
                self.last_completed.set(complete.then_some(val));
            }
        });
    }

    pub(super) fn handle_text_change(&self, next_text: &str) {
        if untrack(|| self.disabled.get()) { return; }
        if untrack(|| self.read_only.get()) { self.bump_gen(); return; }
        let was_select_all = self.take_select_all();
        if !was_select_all && self.consume_matching_key_delete(next_text) {
            if next_text != untrack(|| self.state.with(PinInputState::value)) { self.bump_gen(); }
            return;
        }
        if was_select_all {
            self.set_value(next_text);
            return;
        }
        let prev = untrack(|| self.state.with(PinInputState::value));
        let changed = batch(|| {
            if let Some(dir) = untrack(|| self.state.with(|s| s.preview_text_input_dir(&prev, next_text))) {
                self.last_direction.set(dir);
            }
            let changed = self.state.with_mut(|s| s.apply_text_input(&prev, next_text));
            self.bump_gen();
            if changed { self.change_rev.with_mut(|r| *r = r.wrapping_add(1)); }
            changed
        });
        if changed { self.emit_value_callbacks(); }
    }

    pub(super) fn handle_key_down(&self, key: &str) {
        let is_ro = untrack(|| self.read_only.get());
        let rtl = untrack(|| self.is_rtl.get());
        match key {
            "Backspace" => {
                if is_ro { return; }
                if self.take_select_all() { self.clear(); return; }
                let (pre, will_change) = untrack(|| {
                    self.state.with(|s| {
                        let will = s.slot(s.active_index()).is_some()
                            || (s.active_index() > 0 && s.slot(s.active_index() - 1).is_some());
                        (s.value(), will)
                    })
                });
                let changed = batch(|| {
                    if will_change { self.last_direction.set(-1); }
                    let changed = self.state.with_mut(PinInputState::backspace);
                    self.bump_gen();
                    if changed { self.change_rev.with_mut(|r| *r = r.wrapping_add(1)); }
                    changed
                });
                if changed {
                    self.record_key_delete(pre);
                    self.emit_value_callbacks();
                }
            }
            "Delete" => {
                if is_ro { return; }
                if self.take_select_all() { self.clear(); return; }
                self.clear_pending_deletes();
                let will_change = untrack(|| self.state.with(|s| s.slot(s.active_index()).is_some()));
                let changed = batch(|| {
                    if will_change { self.last_direction.set(-1); }
                    let changed = self.state.with_mut(PinInputState::delete);
                    self.bump_gen();
                    if changed { self.change_rev.with_mut(|r| *r = r.wrapping_add(1)); }
                    changed
                });
                if changed { self.emit_value_callbacks(); }
            }
            "ArrowLeft" => { self.reset_input_transient(); self.state.with_mut(|s| s.move_visual(-1, rtl)); }
            "ArrowRight" => { self.reset_input_transient(); self.state.with_mut(|s| s.move_visual(1, rtl)); }
            "Home" => { self.reset_input_transient(); self.state.with_mut(|s| s.focus(0)); }
            "End" => { self.reset_input_transient(); self.state.with_mut(|s| { let last = s.len().saturating_sub(1); s.focus(last); }); }
            "Escape" | "Tab" => { self.reset_input_transient(); }
            _ => { self.clear_pending_deletes(); }
        }
    }
}

/// Per-slot reactive context provided by [`Slot`](super::Slot) for custom slot children.
///
/// Retrieve via [`use_pin_input_slot`].
#[derive(Clone, Copy)]
pub struct PinInputSlotContext {
    root: Option<PinInputContext>,
    index: usize,
}

impl PinInputSlotContext {
    pub(super) const fn new(root: Option<PinInputContext>, index: usize) -> Self {
        Self { root, index }
    }

    /// Zero-based index of this slot.
    #[inline]
    #[must_use]
    pub const fn index(&self) -> usize {
        self.index
    }

    /// Character currently stored in this slot, if any (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn char(&self) -> Option<char> {
        self.root.and_then(|r| r.slot(self.index))
    }

    /// Returns `true` when this slot holds a character (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_filled(&self) -> bool {
        self.char().is_some()
    }

    /// Returns `true` when the enclosing PinInput is focused and this slot is the active slot
    /// (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.root
            .is_some_and(|r| r.focused() && r.active_index() == self.index)
    }

    /// Returns `true` while the enclosing PinInput holds focus (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_focused(&self) -> bool {
        self.root.is_some_and(|r| r.focused())
    }

    /// Returns `true` when the enclosing PinInput masks characters.
    #[inline]
    #[must_use]
    pub fn is_masked(&self) -> bool {
        self.root.is_some_and(|r| r.mask())
    }

    /// Returns `true` when the enclosing PinInput is disabled (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_disabled(&self) -> bool {
        self.root.is_some_and(|r| r.disabled())
    }

    /// Returns `true` when the enclosing PinInput is read-only (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.root.is_some_and(|r| r.read_only())
    }

    /// Current validation / verification [`PinInputStatus`] (subscribes reactively).
    #[inline]
    #[must_use]
    pub fn status(&self) -> PinInputStatus {
        self.root.map_or(PinInputStatus::Idle, |r| r.status())
    }
}

/// Returns the enclosing [`PinInputContext`], if mounted inside a [`Root`](super::Root).
#[inline]
pub fn use_pin_input() -> Option<PinInputContext> {
    try_use_context::<PinInputContext>()
}

/// Returns the enclosing [`PinInputSlotContext`], if mounted inside a [`Slot`](super::Slot).
#[inline]
pub fn use_pin_input_slot() -> Option<PinInputSlotContext> {
    try_use_context::<PinInputSlotContext>()
}
