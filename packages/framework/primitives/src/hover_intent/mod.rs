//! One hover-intent implementation for every hover-triggered overlay (tooltips, hover cards):
//! open delay with warm-group peer handoff and entrance-animation skipping, close grace, and the
//! safe-polygon corridor that keeps the content open while the pointer crosses the gap to it.
//!
//! [`HoverIntent`] and [`HoverGroupState`] are the pure state machines; [`use_hover_intent`] and
//! [`use_hover_intent_with_kind`] wire them to a trigger node, a content node, a shared
//! [`HoverIntentGroup`], cancellable `nativeview_timer` delays, and the root pointer stream,
//! returning a `Copy` [`HoverIntentController`] whose `bind_*` methods attach the listeners.

mod group;
mod near;
mod state;

pub use group::{
    HoverIntentGroup, HoverIntentGroupConfig, clear_focus_return_suppression,
    consume_focus_return_suppression_any, consume_focus_return_suppression_at,
    default_hover_intent_group, ensure_surface_focus_suppression, is_focus_return_suppressed_at,
    last_close_ms, provide_hover_intent_group, provide_hover_intent_group_for, record_close_ms,
    reset_warm_group, suppress_focus_return, suppress_focus_return_for, suppress_focus_return_ms,
    use_hover_intent_group,
};
pub use near::{PointerNear, use_pointer_near};
pub use state::{
    FOCUS_RETURN_SUPPRESS_MS, HoverGroupState, HoverIntent, HoverIntentAction, HoverIntentKind,
    HoverOpenKind, HoverReasons, WARM_GROUP_WINDOW_MS, WarmGroupSnapshot, is_hover_pointer,
};

use nativeview_abi::InteractionEvent;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    Callback, LocalSignal, ReadSignal, Signal, StoredValue, Task, create_effect, on_cleanup,
    untrack,
};
use nativeview_store::ValidatedEvent;
use nativeview_view::{EventCx, Node, NodeRef, use_node_rect, use_node_ref, use_root_pointer};

use crate::hover_corridor::{PointerSample, layout_to_rect};

/// Tooltip open delay (ms): long enough that sweeping across controls shows nothing.
pub const TOOLTIP_OPEN_DELAY_MS: u32 = 350;
/// Tooltip close grace (ms) for reaching the tooltip text (WCAG 1.4.13).
pub const TOOLTIP_CLOSE_DELAY_MS: u32 = 100;
/// Hover card open delay (ms).
pub const HOVER_CARD_OPEN_DELAY_MS: u32 = 220;
/// Hover card close grace (ms) for reaching interactive controls inside the card.
pub const HOVER_CARD_CLOSE_DELAY_MS: u32 = 160;

/// Reactive handle over one trigger + content [`HoverIntent`] (see [`use_hover_intent`]).
#[derive(Clone, Copy)]
pub struct HoverIntentController {
    state: StoredValue<HoverIntent>,
    pending: StoredValue<Option<Task>>,
    group: StoredValue<HoverIntentGroup>,
    member_id: u64,
    instant: Signal<bool>,
    morph_delta: LocalSignal<Option<(f32, f32)>>,
    pointer_down_focus: StoredValue<bool>,
    is_open_fn: Callback<(), bool>,
    set_open: Callback<bool>,
    peer_close: Callback<()>,
    trigger_ref: NodeRef,
    trigger_rect: ReadSignal<Option<LayoutRect>>,
    content_ref: NodeRef,
    content_rect: ReadSignal<Option<LayoutRect>>,
}

/// Creates the hover intent of one trigger + content pair using the default [`HoverIntentKind::Tooltip`]
/// group (or an enclosing [`HoverIntentGroup`] context if provided).
///
/// `is_open` and `delays` (`(open_delay_ms, close_delay_ms)`) are read reactively; `set_open`
/// receives every open/close decision (it owns controlled vs. uncontrolled state). While open,
/// pointer moves anywhere on the surface feed the corridor.
pub fn use_hover_intent(
    is_open: impl Fn() -> bool + Copy + 'static,
    delays: impl Fn() -> (u32, u32) + 'static,
    set_open: Callback<bool>,
) -> HoverIntentController {
    use_hover_intent_with_kind(HoverIntentKind::Tooltip, is_open, delays, set_open)
}

/// Creates the hover intent of one trigger + content pair scoped to `kind` (or an enclosing
/// matching [`HoverIntentGroup`] context).
pub fn use_hover_intent_with_kind(
    kind: HoverIntentKind,
    is_open: impl Fn() -> bool + Copy + 'static,
    delays: impl Fn() -> (u32, u32) + 'static,
    set_open: Callback<bool>,
) -> HoverIntentController {
    ensure_surface_focus_suppression();
    let resolved_group = use_hover_intent_group(kind);
    let member_id = group::next_member_id();
    let (od, cd) = untrack(&delays);
    let ww = resolved_group
        .config()
        .warm_window_ms
        .unwrap_or(WARM_GROUP_WINDOW_MS);
    let mut initial = HoverIntent::new(od, cd);
    initial.warm_window_ms = ww;
    let state = StoredValue::new(initial);
    let pending = StoredValue::new(Option::<Task>::None);
    let instant = Signal::new(false);
    let morph_delta = LocalSignal::new(Option::<(f32, f32)>::None);
    let is_open_fn = Callback::new(move |()| untrack(is_open));

    let group_cleanup = resolved_group.clone();
    on_cleanup(move || {
        cancel(pending);
        group_cleanup.unregister(member_id);
    });

    // Sync reactive delay props independently so changing delays never cancels an in-flight timer.
    create_effect(move || {
        let (od, cd) = delays();
        let _ = state.try_write(|st| {
            st.open_delay_ms = od;
            st.close_delay_ms = cd;
            st.warm_window_ms = ww;
        });
    });

    // Sync external/controlled `is_open` transitions cleanly without leaking stale `instant`.
    let group_eff = resolved_group.clone();
    create_effect(move || {
        let open = is_open();
        if !open {
            cancel(pending);
            group_eff.unregister(member_id);
            let _ = morph_delta.try_set(None);
            let _ = state.try_write(|st| st.sync_open(false));
        } else {
            let was_open = state.try_with(|st| st.is_open).unwrap_or(false);
            if !was_open {
                let _ = instant.try_set(false);
                let _ = morph_delta.try_set(None);
                let _ = state.try_write(|st| {
                    st.open_kind = HoverOpenKind::Delayed;
                    st.sync_open(true);
                });
            }
        }
    });

    let peer_close = Callback::new(move |()| {
        cancel(pending);
        let _ = morph_delta.try_set(None);
        let _ = state.try_write(|st| {
            let _ = st.on_peer_handoff_close();
        });
        let _ = set_open.try_call(false);
    });

    let group = StoredValue::new(resolved_group);
    let pointer_down_focus = StoredValue::new(false);
    let trigger_ref = use_node_ref();
    let content_ref = use_node_ref();
    let hi = HoverIntentController {
        state,
        pending,
        group,
        member_id,
        instant,
        morph_delta,
        pointer_down_focus,
        is_open_fn,
        set_open,
        peer_close,
        trigger_ref,
        trigger_rect: use_node_rect(trigger_ref),
        content_ref,
        content_rect: use_node_rect(content_ref),
    };
    use_root_pointer(InteractionEvent::PointerMove, is_open, move |cx| {
        let sample = PointerSample::from_event(cx.event());
        let (t, c) = hi.rects();
        if let Ok(Some(act)) = hi.state.try_write(|st| st.on_pointer_move(sample, t, c)) {
            hi.run(act);
        }
    });
    hi
}

fn cancel(pending: StoredValue<Option<Task>>) {
    if let Some(task) = pending.try_write(Option::take).ok().flatten() {
        task.cancel();
    }
}

fn compute_warm_morph_delta(
    prev: Option<crate::positioning::Rect>,
    cur: Option<crate::positioning::Rect>,
) -> Option<(f32, f32)> {
    let (p, c) = (prev?, cur?);
    let dx = (p.x + p.width * 0.5) - (c.x + c.width * 0.5);
    let dy = (p.y + p.height * 0.5) - (c.y + c.height * 0.5);
    if !dx.is_finite() || !dy.is_finite() {
        return None;
    }
    let dist = dx.abs() + dy.abs();
    if dist < 1.0 || dist > 480.0 {
        None
    } else {
        Some((dx, dy))
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_open(
    state: StoredValue<HoverIntent>,
    group: StoredValue<HoverIntentGroup>,
    member_id: u64,
    instant: Signal<bool>,
    morph_delta: LocalSignal<Option<(f32, f32)>>,
    trigger_rect: ReadSignal<Option<LayoutRect>>,
    is_open_fn: Callback<(), bool>,
    set_open: Callback<bool>,
    peer_close: Callback<()>,
) {
    let is_inst = state
        .try_with(|st| st.open_kind.is_instant())
        .unwrap_or(false);
    let _ = instant.try_set(is_inst);
    let cur_rect = untrack(|| trigger_rect.get()).map(layout_to_rect);
    let group_handle = group.try_with(Clone::clone).ok();
    let prev_rect = group_handle
        .as_ref()
        .and_then(|g| g.activate_with_rect(member_id, cur_rect, peer_close));
    let delta = if is_inst {
        compute_warm_morph_delta(prev_rect, cur_rect)
    } else {
        None
    };
    let _ = morph_delta.try_set(delta);
    let _ = set_open.try_call(true);
    // If a controlled `open` prop vetoed the open, roll back internal and group active state.
    if is_open_fn.try_call(()) == Some(false) {
        if let Some(ref g) = group_handle {
            g.unregister(member_id);
        }
        let _ = instant.try_set(false);
        let _ = morph_delta.try_set(None);
        let _ = state.try_write(|st| st.sync_open(false));
    }
}

fn commit_close(
    group: StoredValue<HoverIntentGroup>,
    member_id: u64,
    set_open: Callback<bool>,
    explicit_dismiss: bool,
) {
    if let Ok(g) = group.try_with(Clone::clone) {
        if explicit_dismiss {
            g.dismiss(member_id);
        } else {
            g.deactivate(member_id, nativeview_timer::now_ms());
        }
    }
    let _ = set_open.try_call(false);
}

impl HoverIntentController {
    /// Whether the content is currently open according to the hover intent.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.state.try_with(|st| st.is_open).unwrap_or(false)
    }

    /// Reactive classification of the current open transition (`Delayed` vs `Instant`).
    #[inline]
    pub fn open_kind(&self) -> HoverOpenKind {
        if self.instant.get() {
            HoverOpenKind::Instant
        } else {
            HoverOpenKind::Delayed
        }
    }

    /// `true` when the current open skipped the delay via a warm-group handoff and should skip
    /// entrance animations.
    #[inline]
    pub fn is_instant(&self) -> bool {
        self.instant.get()
    }

    /// Initial `(dx, dy)` offset from the previously active warm-group sibling's trigger center to
    /// this trigger's center for smooth shared-geometry morphing (`None` on cold opens).
    #[inline]
    pub fn morph_delta(&self) -> Option<(f32, f32)> {
        self.morph_delta.get()
    }

    /// Measured layout rect of the trigger bound by [`Self::bind_trigger`].
    #[inline]
    pub fn trigger_layout_rect(&self) -> Option<LayoutRect> {
        self.trigger_rect.get()
    }

    /// Measured layout rect of the content bound by [`Self::bind_content`].
    #[inline]
    pub fn content_layout_rect(&self) -> Option<LayoutRect> {
        self.content_rect.get()
    }

    /// The node ref bound by [`Self::bind_trigger`].
    #[inline]
    pub const fn trigger_ref(&self) -> NodeRef {
        self.trigger_ref
    }

    /// The node ref bound by [`Self::bind_content`].
    #[inline]
    pub const fn content_ref(&self) -> NodeRef {
        self.content_ref
    }

    fn rects(
        &self,
    ) -> (
        Option<crate::positioning::Rect>,
        Option<crate::positioning::Rect>,
    ) {
        untrack(|| {
            (
                self.trigger_rect.get().map(layout_to_rect),
                self.content_rect.get().map(layout_to_rect),
            )
        })
    }

    fn snapshot(&self) -> WarmGroupSnapshot {
        self.group
            .try_with(Clone::clone)
            .map(|g| g.snapshot(self.member_id))
            .unwrap_or_default()
    }

    fn apply(&self, f: impl FnOnce(&mut HoverIntent) -> HoverIntentAction) {
        if let Ok(act) = self.state.try_write(f) {
            self.run_with_mode(act, false);
        }
    }

    /// Runs `action`: cancels any pending timer, then opens/closes now or schedules a timer whose
    /// expiry re-checks the state ([`HoverIntent::on_open_timer`] / `on_close_timer`).
    pub fn run(&self, action: HoverIntentAction) {
        self.run_with_mode(action, false);
    }

    fn run_with_mode(&self, action: HoverIntentAction, explicit_dismiss: bool) {
        cancel(self.pending);
        let (delay_ms, opening) = match action {
            HoverIntentAction::OpenNow => {
                commit_open(
                    self.state,
                    self.group,
                    self.member_id,
                    self.instant,
                    self.morph_delta,
                    self.trigger_rect,
                    self.is_open_fn,
                    self.set_open,
                    self.peer_close,
                );
                return;
            }
            HoverIntentAction::CloseNow => {
                let _ = self.morph_delta.try_set(None);
                commit_close(self.group, self.member_id, self.set_open, explicit_dismiss);
                return;
            }
            HoverIntentAction::CancelTimers => return,
            HoverIntentAction::ScheduleOpen(ms) => (ms, true),
            HoverIntentAction::ScheduleClose(ms) => (ms, false),
        };
        let (
            state,
            pending,
            group,
            member_id,
            instant,
            morph_delta,
            trigger_rect,
            is_open_fn,
            set_open,
            peer_close,
        ) = (
            self.state,
            self.pending,
            self.group,
            self.member_id,
            self.instant,
            self.morph_delta,
            self.trigger_rect,
            self.is_open_fn,
            self.set_open,
            self.peer_close,
        );
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            let _ = pending.try_write(|slot| slot.take());
            let fired = state.try_write(|st| {
                if opening {
                    st.on_open_timer()
                } else {
                    st.on_close_timer()
                }
            });
            match fired {
                Ok(HoverIntentAction::OpenNow) => {
                    commit_open(
                        state,
                        group,
                        member_id,
                        instant,
                        morph_delta,
                        trigger_rect,
                        is_open_fn,
                        set_open,
                        peer_close,
                    );
                }
                Ok(HoverIntentAction::CloseNow) => {
                    let _ = morph_delta.try_set(None);
                    commit_close(group, member_id, set_open, false);
                }
                _ => {}
            }
        });
        let _ = self.pending.try_write(|slot| *slot = task);
    }

    /// The pointer entered the trigger (touch contacts are ignored).
    pub fn trigger_enter(&self, ev: &ValidatedEvent<'_>) {
        if is_hover_pointer(ev.pointer_type()) {
            let now = nativeview_timer::now_ms();
            let snap = self.snapshot();
            self.apply(|st| st.on_trigger_enter(now, snap));
        }
    }

    /// The pointer left the trigger (touch contacts are ignored).
    pub fn trigger_leave(&self, ev: &ValidatedEvent<'_>) {
        if is_hover_pointer(ev.pointer_type()) {
            let sample = PointerSample::from_event(ev);
            let (t, c) = self.rects();
            self.apply(|st| st.on_trigger_leave(sample, t, c));
        }
    }

    /// The pointer entered the content (touch contacts are ignored).
    pub fn content_enter(&self, ev: &ValidatedEvent<'_>) {
        if is_hover_pointer(ev.pointer_type()) {
            self.apply(HoverIntent::on_content_enter);
        }
    }

    /// The pointer left the content (touch contacts are ignored).
    pub fn content_leave(&self, ev: &ValidatedEvent<'_>) {
        if is_hover_pointer(ev.pointer_type()) {
            self.apply(HoverIntent::on_content_leave);
        }
    }

    /// Marks a pointer press on the trigger so pointer-initiated focus does not falsely open it.
    pub fn trigger_pointer_down(&self) {
        self.pointer_down_focus.set(true);
    }

    /// Clears pointer-press focus suppression when the pointer gesture ends/cancels/leaves.
    pub fn clear_pointer_down(&self) {
        self.pointer_down_focus.set(false);
    }

    /// Keyboard focus reached the trigger: opens at once (instantly when warm), suppressing
    /// focus-return false triggers right after an overlay closes (single-shot) or pointer-click focus.
    pub fn focus(&self) {
        self.focus_for(None);
    }

    /// Target-aware variant of [`Self::focus`] checking surface+target-scoped focus-return
    /// suppression against any candidate ID in `targets` (e.g. wrapper trigger ID and focused
    /// child control ID).
    pub fn focus_for_targets(&self, targets: &[&str]) {
        let now = nativeview_timer::now_ms();
        let snap = self.snapshot();
        let from_pointer = self.pointer_down_focus.get();
        if from_pointer {
            self.pointer_down_focus.set(false);
        }
        let suppressed = from_pointer || consume_focus_return_suppression_any(now, targets);
        self.apply(|st| st.on_focus_checked(now, snap, suppressed));
    }

    /// Target-aware variant of [`Self::focus`] checking scoped focus-return suppression for
    /// `trigger_id`.
    pub fn focus_for(&self, trigger_id: Option<&str>) {
        match trigger_id {
            Some(id) => self.focus_for_targets(&[id]),
            None => self.focus_for_targets(&[]),
        }
    }

    /// Keyboard focus left the trigger.
    pub fn blur(&self) {
        self.pointer_down_focus.set(false);
        self.apply(HoverIntent::on_blur);
    }

    /// Opens or closes explicitly (press / activation key).
    pub fn toggle(&self) {
        let was_open = self.is_open();
        if let Ok(act) = self.state.try_write(HoverIntent::on_toggle) {
            self.run_with_mode(act, was_open);
        }
    }

    /// Closes at once (`Escape`, light dismiss, close request) and cools the warm group.
    pub fn dismiss(&self) {
        if let Ok(act) = self.state.try_write(HoverIntent::on_dismiss) {
            self.run_with_mode(act, true);
        }
    }

    /// Handles a trigger `KeyDown`: a plain `Escape` cancels any pending open timer without
    /// consuming the event, and when open dismisses immediately while stopping propagation so an
    /// enclosing dialog does not close too. Returns `true` only when open and consumed.
    pub fn escape_key(&self, cx: &mut EventCx<'_, ValidatedEvent<'_>>) -> bool {
        let ev = cx.event();
        if ev.is_composing()
            || ev.meta()
            || ev.ctrl()
            || ev.alt()
            || ev.shift()
            || !matches!(ev.key(), "Escape" | "Esc")
        {
            return false;
        }
        if self.is_open() {
            cx.stop_propagation();
            self.dismiss();
            return true;
        }
        let had_pending = self.pending.try_with(Option::is_some).unwrap_or(false);
        if had_pending {
            cancel(self.pending);
            let _ = self.state.try_write(|st| {
                st.reasons = HoverReasons::default();
                st.corridor.reset();
            });
        }
        false
    }

    /// Binds the trigger with an optional `trigger_id` for target-scoped focus-return suppression.
    pub fn bind_trigger_with_id(self, trigger_id: Option<String>, node: Node) -> Node {
        node.node_ref(self.trigger_ref)
            .on_pointer(InteractionEvent::PointerDown, move |_| {
                self.trigger_pointer_down();
            })
            .on_pointer(InteractionEvent::PointerUp, move |_| {
                self.clear_pointer_down();
            })
            .on_pointer(InteractionEvent::PointerCancel, move |_| {
                self.clear_pointer_down();
            })
            .on_pointer(InteractionEvent::PointerEnter, move |cx| {
                self.trigger_enter(cx.event())
            })
            .on_pointer(InteractionEvent::PointerLeave, move |cx| {
                self.clear_pointer_down();
                self.trigger_leave(cx.event())
            })
            .on_focus(move |_| self.focus_for(trigger_id.as_deref()))
            .on_blur(move |_| self.blur())
    }

    /// Binds the trigger: node ref (for the corridor geometry), hover enter/leave, pointer-down
    /// focus suppression (cleared on up/cancel/leave), and focus/blur.
    pub fn bind_trigger(self, node: Node) -> Node {
        self.bind_trigger_with_id(None, node)
    }

    /// Binds the floating content: node ref, hover enter/leave bridge, and the overlay `close`
    /// request (`Escape` / light dismiss) to [`Self::dismiss`].
    pub fn bind_content(self, node: Node) -> Node {
        node.node_ref(self.content_ref)
            .on_pointer(InteractionEvent::PointerEnter, move |cx| {
                self.content_enter(cx.event())
            })
            .on_pointer(InteractionEvent::PointerLeave, move |cx| {
                self.content_leave(cx.event())
            })
            .on_custom("close", move |_| self.dismiss())
    }
}
