//! One hover-intent implementation for every hover-triggered overlay (tooltips, hover cards):
//! open delay with warm-group skip, close grace, and the safe-polygon corridor that keeps the
//! content open while the pointer crosses the gap to it.
//!
//! [`HoverIntent`] is the pure state machine; [`use_hover_intent`] wires it to a trigger node, a
//! content node, cancellable `nativeview_timer` delays, and the root pointer stream, returning a
//! `Copy` [`HoverIntentController`] whose `bind_*` methods attach the listeners.

mod state;

pub use state::{
    HoverIntent, HoverIntentAction, HoverReasons, WARM_GROUP_WINDOW_MS, is_hover_pointer,
    last_close_ms, record_close_ms, reset_warm_group,
};

use nativeview_abi::InteractionEvent;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    Callback, ReadSignal, StoredValue, Task, create_effect, on_cleanup, untrack,
};
use nativeview_store::ValidatedEvent;
use nativeview_view::{EventCx, Node, NodeRef, use_node_rect, use_node_ref, use_root_pointer_move};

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
    set_open: Callback<bool>,
    trigger_ref: NodeRef,
    trigger_rect: ReadSignal<Option<LayoutRect>>,
    content_ref: NodeRef,
    content_rect: ReadSignal<Option<LayoutRect>>,
}

/// Creates the hover intent of one trigger + content pair.
///
/// `is_open` and `delays` (`(open_delay_ms, close_delay_ms)`) are read reactively; `set_open`
/// receives every open/close decision (it owns controlled vs. uncontrolled state). While open,
/// pointer moves anywhere on the surface feed the corridor.
pub fn use_hover_intent(
    is_open: impl Fn() -> bool + Copy + 'static,
    delays: impl Fn() -> (u32, u32) + 'static,
    set_open: Callback<bool>,
) -> HoverIntentController {
    let (od, cd) = untrack(&delays);
    let state = StoredValue::new(HoverIntent::new(od, cd));
    let pending = StoredValue::new(Option::<Task>::None);
    on_cleanup(move || cancel(pending));
    create_effect(move || {
        let open = is_open();
        let (od, cd) = delays();
        if !open {
            cancel(pending);
        }
        state.with_mut(|st| {
            st.open_delay_ms = od;
            st.close_delay_ms = cd;
            st.sync_open(open);
        });
    });
    let set_open = Callback::new(move |next: bool| {
        if !next && untrack(is_open) {
            record_close_ms(nativeview_timer::now_ms());
        }
        let _ = set_open.try_call(next);
    });
    let trigger_ref = use_node_ref();
    let content_ref = use_node_ref();
    let hi = HoverIntentController {
        state,
        pending,
        set_open,
        trigger_ref,
        trigger_rect: use_node_rect(trigger_ref),
        content_ref,
        content_rect: use_node_rect(content_ref),
    };
    use_root_pointer_move(is_open, move |cx| {
        let sample = PointerSample::from_event(cx.event());
        let (t, c) = hi.rects();
        if let Some(act) = hi.state.with_mut(|st| st.on_pointer_move(sample, t, c)) {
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

impl HoverIntentController {
    /// Whether the content is currently open according to the hover intent.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.state.with(|st| st.is_open)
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

    fn apply(&self, f: impl FnOnce(&mut HoverIntent) -> HoverIntentAction) {
        if let Ok(act) = self.state.try_write(f) {
            self.run(act);
        }
    }

    /// Runs `action`: cancels any pending timer, then opens/closes now or schedules a timer whose
    /// expiry re-checks the state ([`HoverIntent::on_open_timer`] / `on_close_timer`).
    pub fn run(&self, action: HoverIntentAction) {
        cancel(self.pending);
        let (delay_ms, opening) = match action {
            HoverIntentAction::OpenNow => {
                let _ = self.set_open.try_call(true);
                return;
            }
            HoverIntentAction::CloseNow => {
                let _ = self.set_open.try_call(false);
                return;
            }
            HoverIntentAction::CancelTimers => return,
            HoverIntentAction::ScheduleOpen(ms) => (ms, true),
            HoverIntentAction::ScheduleClose(ms) => (ms, false),
        };
        let (state, pending, set_open) = (self.state, self.pending, self.set_open);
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
                    let _ = set_open.try_call(true);
                }
                Ok(HoverIntentAction::CloseNow) => {
                    let _ = set_open.try_call(false);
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
            self.apply(|st| st.on_trigger_enter(now, last_close_ms()));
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

    /// Keyboard focus reached the trigger: opens at once.
    pub fn focus(&self) {
        self.apply(HoverIntent::on_focus);
    }

    /// Keyboard focus left the trigger.
    pub fn blur(&self) {
        self.apply(HoverIntent::on_blur);
    }

    /// Opens or closes explicitly (press / activation key).
    pub fn toggle(&self) {
        self.apply(HoverIntent::on_toggle);
    }

    /// Closes at once (`Escape`, light dismiss, close request).
    pub fn dismiss(&self) {
        self.apply(HoverIntent::on_dismiss);
    }

    /// Handles a trigger `KeyDown`: a plain `Escape` dismisses (and stops propagation while open
    /// so an enclosing dialog does not close too). Returns whether the key was `Escape`.
    pub fn escape_key(&self, cx: &mut EventCx<'_, ValidatedEvent<'_>>) -> bool {
        let ev = cx.event();
        if ev.is_composing()
            || ev.meta()
            || ev.ctrl()
            || ev.alt()
            || !matches!(ev.key(), "Escape" | "Esc")
        {
            return false;
        }
        if self.is_open() {
            cx.stop_propagation();
        }
        self.dismiss();
        true
    }

    /// Binds the trigger: node ref (for the corridor geometry), hover enter/leave, focus/blur.
    pub fn bind_trigger(self, node: Node) -> Node {
        node.node_ref(self.trigger_ref)
            .on_pointer(InteractionEvent::PointerEnter, move |cx| {
                self.trigger_enter(cx.event())
            })
            .on_pointer(InteractionEvent::PointerLeave, move |cx| {
                self.trigger_leave(cx.event())
            })
            .on_focus(move |_| self.focus())
            .on_blur(move |_| self.blur())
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
