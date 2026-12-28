//! Pointer-gated [`PullToRefresh`] container with `.on_scroll`/`.on_pointer` Web-delegated
//! registration, engine-parity nested-scroll arbitration (`Scroll` + `Visual::overflow_y`),
//! `PointerKey` + `MAX_ACTIVE_POINTERS` multi-touch lifecycle tracking, owner-safe pointer
//! capture release, `PointerUp` final displacement/scroll recheck, threshold-crossing haptic hook,
//! and an accessible Undo banner.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey};
use nativeview_interop::traits::{PointerKind, ReducedMotion, use_trait};
use nativeview_primitives::craft::{
    ControlCursorRole, PullPhase, should_allow_pull, use_cursor_policy,
};
use nativeview_primitives::is_activation_key;
use nativeview_reactive::{Callback, create_effect, untrack};
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaLive, AriaRole, Overflow, OverscrollBehavior, Scroll, Visual};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Minimum downward vertical movement in logical pixels before pull activates.
const PULL_SLOP_PX: f32 = 6.0;

/// Pure final-displacement resolver for `PointerUp`: returns `None` when the scroll container is
/// no longer at top (`scroll_y > 0.5`) or when any coordinate is non-finite (cancelling the pull
/// instead of committing an armed refresh).
#[inline]
pub fn resolve_pull_release_delta(scroll_y: f32, start_y: f32, end_y: f32) -> Option<f32> {
    if !scroll_y.is_finite() || scroll_y > 0.5 || !start_y.is_finite() || !end_y.is_finite() {
        return None;
    }
    Some((end_y - start_y - PULL_SLOP_PX).max(0.0))
}

#[derive(Clone, Copy, Default)]
struct PullGestureTracker {
    scroll_y: f32,
    /// Active concurrent pointers tracked by device-typed [`PointerKey`] (`MAX_ACTIVE_POINTERS`).
    active_pointers: [Option<PointerKey>; MAX_ACTIVE_POINTERS],
    /// Primary pointer watched for downward pull intent.
    candidate_pointer: Option<PointerKey>,
    /// Pointer currently holding W3C pointer capture on the viewport (must only be released on
    /// that exact pointer's own `EventCx`).
    captured_pointer: Option<PointerKey>,
    /// Deferred capture release scheduled when a second pointer cancels the active pull.
    pending_capture_release: Option<PointerKey>,
    /// True ONLY once vertical downward drag exceeds `PULL_SLOP_PX` and dominates horizontal drift.
    pull_active: bool,
    start_x: f32,
    start_y: f32,
}

impl PullGestureTracker {
    #[inline]
    fn active_count(&self) -> usize {
        self.active_pointers.iter().filter(|p| p.is_some()).count()
    }

    #[inline]
    fn add_pointer(&mut self, key: PointerKey) {
        if self.active_pointers.contains(&Some(key)) {
            return;
        }
        if let Some(slot) = self.active_pointers.iter_mut().find(|s| s.is_none()) {
            *slot = Some(key);
        } else {
            // Evict oldest entry when 11th distinct pointer arrives, matching `CaptureMirror`.
            self.active_pointers.rotate_left(1);
            self.active_pointers[MAX_ACTIVE_POINTERS - 1] = Some(key);
        }
    }

    #[inline]
    fn remove_pointer(&mut self, key: PointerKey) {
        for slot in &mut self.active_pointers {
            if *slot == Some(key) {
                *slot = None;
            }
        }
    }

    #[inline]
    fn clear_all_pointers(&mut self) {
        self.active_pointers = [None; MAX_ACTIVE_POINTERS];
    }

    #[inline]
    fn take_capture_for(&mut self, key: PointerKey) -> bool {
        if self.captured_pointer == Some(key) || self.pending_capture_release == Some(key) {
            self.captured_pointer = None;
            self.pending_capture_release = None;
            true
        } else {
            false
        }
    }

    #[inline]
    fn clear_candidate_if(&mut self, key: PointerKey) -> bool {
        if self.candidate_pointer == Some(key) {
            let was_active = self.pull_active;
            self.pull_active = false;
            self.candidate_pointer = None;
            was_active
        } else {
            false
        }
    }

    #[inline]
    fn defer_cancel(&mut self) -> bool {
        let was_active = self.pull_active;
        self.pull_active = false;
        if self.captured_pointer.is_some() {
            self.pending_capture_release = self.captured_pointer;
        }
        self.candidate_pointer = None;
        was_active
    }
}

#[inline]
fn fire_opt(cb: Option<Callback<()>>) {
    if let Some(c) = cb {
        let _ = c.try_call(());
    }
}

/// Matches the engine's effective vertical scroll-axis policy (`style_cascade::scroll_axes_allow`).
#[inline]
fn node_allows_vertical_scroll(store: &NodeStore, id: NodeId) -> bool {
    match store.try_row::<Scroll>(id).map(|s| s.axes()) {
        Some(a) => a.allow().1,
        None => store
            .try_row::<Visual>(id)
            .is_some_and(|v| matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto)),
    }
}

fn originates_in_nested_vertical_scroll(
    store: &NodeStore,
    origin: NodeId,
    viewport_node: NodeId,
) -> bool {
    let mut cur = Some(origin);
    while let Some(id) = cur {
        if id == viewport_node {
            break;
        }
        if node_allows_vertical_scroll(store, id) {
            return true;
        }
        cur = store.parent(id);
    }
    false
}

/// Overscroll pull-to-refresh container gated to coarse/touch pointers on desktop (so fine
/// pointer wheel never accidentally triggers it), owning its scrollable viewport, arbitrating
/// against nested vertical scroll containers (`Scroll` + `Visual::overflow_y`), deferring
/// activation until downward vertical intent crosses slop, capturing the active pointer with
/// owner-safe release, rechecking `scroll_y` + displacement on `PointerUp`, firing
/// threshold-crossing hooks, and offering an accessible Undo bar.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn PullToRefresh(
    /// Active gesture / undo phase (typically driven by [`nativeview_primitives::craft::PullToRefreshHandle`]).
    #[prop(default)]
    phase: Prop<PullPhase>,
    /// Damped pull displacement in logical pixels.
    #[prop(default = 0.0)]
    pull_px: Prop<f32>,
    /// Optional externally managed vertical scroll offset (`px`); when `None`, tracks live scroll.
    #[prop(default)]
    scroll_y: OptProp<f32>,
    /// Allow fine desktop pointers to opt in (default `false` — coarse/touch only).
    #[prop(default = false)]
    allow_fine_pointer: Prop<bool>,
    /// Optional gesture hook fired once downward vertical pull intent crosses slop at scroll top.
    #[prop(optional, strip_option, into)]
    on_pull_start: Option<Callback<()>>,
    /// Optional gesture hook fired with positive downward raw pull distance (`px`, from 0 after slop).
    #[prop(optional, strip_option, into)]
    on_pull_delta: Option<Callback<f32>>,
    /// Optional gesture hook fired when the user releases an active pull.
    #[prop(optional, strip_option, into)]
    on_pull_end: Option<Callback<()>>,
    /// Optional gesture hook fired when an active pull is cancelled or interrupted.
    #[prop(optional, strip_option, into)]
    on_pull_cancel: Option<Callback<()>>,
    /// Optional haptic/feedback hook fired whenever the pull crosses into (`true`) or back below
    /// (`false`) the armed release threshold.
    #[prop(optional, strip_option, into)]
    on_threshold_cross: Option<Callback<bool>>,
    /// Callback invoked when the user activates the post-refresh Undo button.
    #[prop(optional, strip_option, into)]
    on_undo: Option<Callback<()>>,
    /// Status text while pulling below threshold (default `"Pull to refresh"`).
    #[prop(default)]
    pull_label: OptTextProp,
    /// Status text once armed past threshold (default `"Release to refresh"`).
    #[prop(default)]
    release_label: OptTextProp,
    /// Status text while refreshing (default `"Refreshing…"`).
    #[prop(default)]
    refreshing_label: OptTextProp,
    /// Banner message when Undo is offered (default `"Feed refreshed"`).
    #[prop(default)]
    refreshed_label: OptTextProp,
    /// Undo button caption (default `"Undo"`).
    #[prop(default)]
    undo_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Scrollable feed content wrapped by this container.
    children: AnyView,
) -> impl View {
    let (phase, pull_px, scroll_y, allow_fine_pointer) = (
        phase.into_copy(),
        pull_px.into_copy(),
        scroll_y.into_copy(),
        allow_fine_pointer.into_copy(),
    );
    let (pull_label, release_label, refreshing_label, refreshed_label, undo_label) = (
        pull_label.into_copy(),
        release_label.into_copy(),
        refreshing_label.into_copy(),
        refreshed_label.into_copy(),
        undo_label.into_copy(),
    );
    let (class, nv_style) = (class.into_copy(), nv_style.into_copy());

    let tracker = Rc::new(Cell::new(PullGestureTracker::default()));

    if let Some(cb) = on_threshold_cross {
        let last_armed = Rc::new(Cell::new(untrack(|| phase.get() == PullPhase::Armed)));
        create_effect(move || {
            let cur_phase = phase.get();
            let now_armed = cur_phase == PullPhase::Armed;
            if now_armed != last_armed.get() {
                last_armed.set(now_armed);
                if matches!(cur_phase, PullPhase::Pulling | PullPhase::Armed) {
                    let _ = cb.try_call(now_armed);
                }
            }
        });
    }

    let show_indicator = Prop::Derived(Box::new(move || {
        matches!(
            phase.get(),
            PullPhase::Pulling | PullPhase::Armed | PullPhase::Refreshing
        )
    }));
    let show_undo = Prop::Derived(Box::new(move || phase.get() == PullPhase::UndoAvailable));

    let indicator = Show::new(show_indicator, move || {
        let label = TextProp::Derived(Box::new(move || match phase.get() {
            PullPhase::Armed => release_label
                .get()
                .unwrap_or(Cow::Borrowed("Release to refresh")),
            PullPhase::Refreshing => refreshing_label
                .get()
                .unwrap_or(Cow::Borrowed("Refreshing…")),
            _ => pull_label.get().unwrap_or(Cow::Borrowed("Pull to refresh")),
        }));

        Node::new()
            .data_slot("pull-to-refresh-indicator")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Status)
                    .live(AriaLive::Polite),
            )
            .style(move || {
                let theme = use_theme();
                let reduced = use_trait::<ReducedMotion>();
                let raw = pull_px.get();
                let h = if reduced || phase.get() == PullPhase::Refreshing {
                    32.0
                } else if raw.is_finite() {
                    raw.clamp(0.0, 96.0)
                } else {
                    0.0
                };
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .height_px(h)
                    .width_pct(100.0)
                    .overflow_clip()
                    .color(theme.text.secondary)
                    .font_size(theme.typography.label.size)
                    .font_weight(500)
            })
            .child(Text(label))
    });

    let undo_bar = Show::new(show_undo, move || {
        let msg = TextProp::Derived(Box::new(move || {
            refreshed_label
                .get()
                .unwrap_or(Cow::Borrowed("Feed refreshed"))
        }));
        let btn_lbl = TextProp::Derived(Box::new(move || {
            undo_label.get().unwrap_or(Cow::Borrowed("Undo"))
        }));

        Node::new()
            .data_slot("pull-to-refresh-undo")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Status)
                    .live(AriaLive::Polite),
            )
            .style(move || {
                let theme = use_theme();
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(theme.spacing.sm)
                    .padding_xy(theme.spacing.md, theme.spacing.xs)
                    .radius(theme.radius.sm)
                    .bg(theme.surface.raised)
                    .border(1.0, theme.border.default)
            })
            .child(
                Text(msg)
                    .data_slot("pull-to-refresh-undo-message")
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .color(theme.text.secondary)
                    }),
            )
            .child(
                Node::new()
                    .data_slot("pull-to-refresh-undo-button")
                    .with(InteractionProps::new().focusable(true).tab_index(Some(0)))
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .style(move || {
                        let theme = use_theme();
                        let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                        let focus_ring = theme.border.focus;
                        TypedStyle::row()
                            .align(FlexAlign::Center)
                            .padding_xy(10.0, 4.0)
                            .radius(theme.radius.sm)
                            .bg(theme.status.accent.subtle)
                            .color(theme.status.accent.text)
                            .font_size(theme.typography.label.size)
                            .font_weight(600)
                            .cursor(cursor)
                            .on_focus_visible_with(|p| {
                                p.outline(2.0, focus_ring).outline_offset(2.0)
                            })
                    })
                    .on_press(move |_| {
                        if let Some(cb) = on_undo {
                            let _ = cb.try_call(());
                        }
                    })
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        if is_activation_key(cx.event())
                            && let Some(cb) = on_undo
                        {
                            cx.stop_propagation();
                            let _ = cb.try_call(());
                        }
                    })
                    .child(Text(btn_lbl)),
            )
    });

    let (scroll_t, down_t, move_t, up_t, leave_t, cancel_t, lost_t) = (
        Rc::clone(&tracker),
        Rc::clone(&tracker),
        Rc::clone(&tracker),
        Rc::clone(&tracker),
        Rc::clone(&tracker),
        Rc::clone(&tracker),
        Rc::clone(&tracker),
    );

    let viewport = Node::new()
        .data_slot("pull-to-refresh-viewport")
        .on_scroll(move |ev_cx| {
            let y = ev_cx.event().y();
            if y.is_finite() {
                let mut st = scroll_t.get();
                st.scroll_y = y.max(0.0);
                let was_active = st.scroll_y > 0.5 && st.defer_cancel();
                scroll_t.set(st);
                if was_active {
                    fire_opt(on_pull_cancel);
                }
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
            let Some(key) = ev_cx.pointer_key() else {
                return;
            };
            let ev = ev_cx.event();
            let mut st = down_t.get();
            let had_any = st.active_count() > 0;
            st.add_pointer(key);
            if had_any || st.active_count() > 1 {
                // Preserve capture ownership: schedule release on finger 1's own EventCx rather
                // than calling release_pointer_capture on finger 2's EventCx.
                let was_active = st.defer_cancel();
                down_t.set(st);
                if was_active {
                    fire_opt(on_pull_cancel);
                }
                return;
            }
            let ptr = untrack(use_trait::<PointerKind>);
            let allow_fine = untrack(|| allow_fine_pointer.get());
            let effective_y = untrack(|| scroll_y.get()).unwrap_or(st.scroll_y);
            let (x, y) = (ev.x(), ev.y());
            if !should_allow_pull(ptr, Some(ev.pointer_type()), allow_fine)
                || !effective_y.is_finite()
                || effective_y > 0.5
                || !x.is_finite()
                || !y.is_finite()
                || originates_in_nested_vertical_scroll(
                    ev_cx.store(),
                    ev_cx.target(),
                    ev_cx.current_target(),
                )
            {
                down_t.set(st);
                return;
            }
            st.candidate_pointer = Some(key);
            st.pull_active = false;
            st.start_x = x;
            st.start_y = y;
            down_t.set(st);
        })
        .on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
            let Some(key) = ev_cx.pointer_key() else {
                return;
            };
            let (buttons, x, y) = {
                let ev = ev_cx.event();
                (ev.pointer_buttons(), ev.x(), ev.y())
            };
            let mut st = move_t.get();
            if st.pending_capture_release == Some(key) {
                let _ = ev_cx.release_pointer_capture(ev_cx.current_target());
                st.pending_capture_release = None;
                if st.captured_pointer == Some(key) {
                    st.captured_pointer = None;
                }
                if buttons == 0 {
                    st.remove_pointer(key);
                }
                move_t.set(st);
                return;
            }
            // Clean up any stale pointer slot (including candidate pointers!) if host reports
            // `pointer_buttons() == 0` on move so released-outside pointers never stick.
            if buttons == 0 {
                st.remove_pointer(key);
                if st.take_capture_for(key) {
                    let _ = ev_cx.release_pointer_capture(ev_cx.current_target());
                }
                let was_active = st.clear_candidate_if(key);
                move_t.set(st);
                if was_active {
                    fire_opt(on_pull_cancel);
                }
                return;
            }
            if st.candidate_pointer != Some(key) || st.active_count() != 1 {
                return;
            }
            let effective_y = untrack(|| scroll_y.get()).unwrap_or(st.scroll_y);
            if !effective_y.is_finite() || effective_y > 0.5 {
                let was_active = st.clear_candidate_if(key);
                if st.take_capture_for(key) { let _ = ev_cx.release_pointer_capture(ev_cx.current_target()); }
                move_t.set(st);
                if was_active { fire_opt(on_pull_cancel); }
                return;
            }
            if !x.is_finite() || !y.is_finite() { return; }
            let (dx, dy) = ((x - st.start_x).abs(), y - st.start_y);
            if !st.pull_active {
                if dy <= -PULL_SLOP_PX || (dx > 8.0 && dx >= dy.abs()) {
                    st.candidate_pointer = None;
                    move_t.set(st);
                } else if dy >= PULL_SLOP_PX && dy > dx * 1.25 {
                    st.pull_active = true;
                    if ev_cx.set_pointer_capture(ev_cx.current_target()) { st.captured_pointer = Some(key); }
                    move_t.set(st);
                    fire_opt(on_pull_start);
                    if let Some(cb) = on_pull_delta { let _ = cb.try_call((dy - PULL_SLOP_PX).max(0.0)); }
                }
                return;
            }
            if dx > dy.abs() && dx > 16.0 {
                let _ = st.clear_candidate_if(key);
                if st.take_capture_for(key) { let _ = ev_cx.release_pointer_capture(ev_cx.current_target()); }
                move_t.set(st);
                fire_opt(on_pull_cancel);
                return;
            }
            if let Some(cb) = on_pull_delta { let _ = cb.try_call((dy - PULL_SLOP_PX).max(0.0)); }
        })
        .on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
            let Some(key) = ev_cx.pointer_key() else {
                return;
            };
            let y = ev_cx.event().y();
            let mut st = up_t.get();
            st.remove_pointer(key);
            if st.take_capture_for(key) {
                let _ = ev_cx.release_pointer_capture(ev_cx.current_target());
            }
            let start_y = st.start_y;
            let was_active = st.clear_candidate_if(key);
            up_t.set(st);
            if was_active {
                let effective_y = untrack(|| scroll_y.get()).unwrap_or(st.scroll_y);
                let Some(final_delta) = resolve_pull_release_delta(effective_y, start_y, y) else {
                    fire_opt(on_pull_cancel);
                    return;
                };
                if let Some(cb) = on_pull_delta {
                    let _ = cb.try_call(final_delta);
                }
                fire_opt(on_pull_end);
            }
        })
        .on_pointer(InteractionEvent::PointerLeave, move |ev_cx| {
            let Some(key) = ev_cx.pointer_key() else {
                return;
            };
            let mut st = leave_t.get();
            // Clear any uncaptured pointer (including uncaptured candidates) on PointerLeave so
            // out-of-viewport releases never leak active slots or leave stale candidates.
            if st.captured_pointer != Some(key) {
                st.remove_pointer(key);
                let was_active = st.clear_candidate_if(key);
                leave_t.set(st);
                if was_active {
                    fire_opt(on_pull_cancel);
                }
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |ev_cx| {
            let mut st = cancel_t.get();
            let pid = ev_cx.event().pointer_id();
            let key = ev_cx.pointer_key();
            if pid == u32::MAX {
                st.clear_all_pointers();
            } else if let Some(k) = key {
                st.remove_pointer(k);
            }
            if pid == u32::MAX || key.is_some_and(|k| st.captured_pointer == Some(k)) {
                let _ = ev_cx.release_pointer_capture(ev_cx.current_target());
                st.captured_pointer = None;
                st.pending_capture_release = None;
            }
            let was_active = if pid == u32::MAX || (key.is_some() && st.candidate_pointer == key) {
                let active = st.pull_active;
                st.pull_active = false;
                st.candidate_pointer = None;
                active
            } else {
                false
            };
            cancel_t.set(st);
            if was_active {
                fire_opt(on_pull_cancel);
            }
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |ev_cx| {
            let Some(key) = ev_cx.pointer_key() else {
                return;
            };
            let mut st = lost_t.get();
            let had_capture = st.take_capture_for(key);
            let was_candidate = st.candidate_pointer == Some(key);
            let was_active = st.clear_candidate_if(key);
            if was_candidate || had_capture || ev_cx.event().pointer_buttons() == 0 {
                st.remove_pointer(key);
            }
            lost_t.set(st);
            if was_active {
                fire_opt(on_pull_cancel);
            }
        })
        .style(move || {
            let pointer = use_trait::<PointerKind>();
            let eligible = should_allow_pull(pointer, None, allow_fine_pointer.get());
            let mut st = TypedStyle::col()
                .width_pct(100.0)
                .flex_1()
                .min_height_px(0.0)
                .overflow_y(Overflow::Auto);
            if eligible {
                st = st.overscroll_behavior_y(OverscrollBehavior::Contain);
            }
            st
        })
        .child(children);

    Node::new()
        .test_id(test_id)
        .data_slot("pull-to-refresh")
        .with(with)
        .class(class)
        .style(move || {
            TypedStyle::col()
                .width_pct(100.0)
                .min_height_px(0.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(indicator)
        .child(undo_bar)
        .child(viewport)
}
