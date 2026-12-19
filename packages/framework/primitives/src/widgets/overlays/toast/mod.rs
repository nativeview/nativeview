//! Unstyled headless Toast primitive (`toast::{Provider, Viewport, Root, Title, Description,
//! Action, Close, ToastQueue, ToastController, ToastRecord, ToastPriority,
//! DEFAULT_TOAST_DURATION_MS, use_toast_controller}`).
//!
//! Provides a bounded, deterministic toast queue with `duration_ms` auto-dismiss timers gated by
//! viewport hover pause (`tick(dt_ms)`), top-layer `Overlay` mounting, and WAI-ARIA live regions.

pub mod island;
pub use island::{
    resolve_island_geometry, IslandToastAnchor, IslandToastFrame, IslandToastGeometry,
    IslandToastPhase, IslandToastPhysics, IslandToastRect, CUTOUT_AVOIDANCE_MARGIN_PT,
    SWIPE_DISMISS_DISTANCE_PT, SWIPE_DISMISS_VELOCITY_PT_S, VIEWPORT_SIDE_MARGIN_PT,
};

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    on_cleanup, provide_context, try_use_context, untrack, Callback, LocalSignal,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaLive, AriaRole, Interaction, Overlay, OverlayFlags, OverlayLayer,
};
use nativeview_view::{
    component, table_effect, AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp,
    OptTextProp, Prop, TypedEventModifier, View,
};

use crate::pressable::Pressable;

/// Default auto-dismiss duration for transient toasts (4 seconds).
pub const DEFAULT_TOAST_DURATION_MS: u64 = 4_000;

/// Live-region announcement priority for a toast notification.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToastPriority {
    /// Announced politely when idle (`aria-live="polite"`, `role="status"`).
    #[default]
    Polite = 0,
    /// Announced immediately (`aria-live="assertive"`, `role="alert"`).
    Assertive = 1,
}

impl ToastPriority {
    /// Returns the canonical WAI-ARIA `aria-live` string (`"polite"` or `"assertive"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }
}

/// One queued toast notification record, optionally carrying caller-defined metadata `M`
/// (e.g. visual severity variants in a styled design system).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastRecord<M = ()> {
    /// Unique monotonic toast identifier within its [`ToastQueue`].
    pub id: u64,
    /// Primary toast title.
    pub title: String,
    /// Optional body description.
    pub description: Option<String>,
    /// ARIA live-region priority.
    pub priority: ToastPriority,
    /// Configured auto-dismiss duration in milliseconds, or `None` if sticky.
    pub duration_ms: Option<u64>,
    /// Elapsed display time accumulated via [`ToastQueue::tick`].
    pub elapsed_ms: u64,
    /// Arbitrary caller metadata attached to this toast (defaults to `()`).
    pub meta: M,
}

/// Pure, deterministic toast queue state machine supporting bounded eviction, manual dismiss,
/// clear, pause-on-hover, and `duration_ms` auto-dismiss via [`Self::tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastQueue<M = ()> {
    next_id: u64,
    max_visible: usize,
    paused: bool,
    items: Vec<ToastRecord<M>>,
}

impl<M> Default for ToastQueue<M> {
    fn default() -> Self {
        Self::new(5)
    }
}

impl<M> ToastQueue<M> {
    /// Creates an empty toast queue retaining at most `max_visible` active toasts (clamped to `>= 1`).
    #[must_use]
    pub fn new(max_visible: usize) -> Self {
        Self {
            next_id: 1,
            max_visible: max_visible.max(1),
            paused: false,
            items: Vec::new(),
        }
    }

    /// Returns active toasts in insertion order.
    #[inline]
    pub fn items(&self) -> &[ToastRecord<M>] {
        &self.items
    }

    /// Returns the number of active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when no toasts are active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns `true` when auto-dismiss timers are currently paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Pauses or resumes auto-dismiss timers.
    #[inline]
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Enqueues a toast with explicit `duration_ms` and caller metadata `meta`, returning its ID.
    /// Evicts oldest entries beyond `max_visible`.
    pub fn push_record(
        &mut self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.items.push(ToastRecord {
            id,
            title: title.into(),
            description,
            priority,
            duration_ms,
            elapsed_ms: 0,
            meta,
        });
        while self.items.len() > self.max_visible {
            self.items.remove(0);
        }
        id
    }

    /// Dismisses the toast with `id`, returning `true` if removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|t| t.id != id);
        self.items.len() != before
    }

    /// Clears all queued toasts.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Advances elapsed display time by `dt_ms` and removes expired toasts, returning dismissed
    /// IDs. While [`Self::is_paused`] is `true`, timers do not advance and nothing expires.
    pub fn tick(&mut self, dt_ms: u64) -> Vec<u64> {
        if self.paused {
            return Vec::new();
        }
        let mut expired = Vec::new();
        self.items.retain_mut(|item| {
            item.elapsed_ms = item.elapsed_ms.saturating_add(dt_ms);
            if let Some(limit) = item.duration_ms
                && item.elapsed_ms >= limit
            {
                expired.push(item.id);
                false
            } else {
                true
            }
        });
        expired
    }
}

impl ToastQueue<()> {
    /// Enqueues a headless toast with `duration_ms` (`None` for sticky) and returns its ID.
    pub fn push(
        &mut self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
    ) -> u64 {
        self.push_record(title, description, priority, duration_ms, ())
    }
}

/// Reactive headless toast queue controller supporting push, dismiss, clear, pause-on-hover,
/// and deterministic `tick(dt_ms)` auto-dismiss.
pub struct ToastController<M: 'static = ()> {
    queue: LocalSignal<ToastQueue<M>>,
}

impl<M: 'static> Clone for ToastController<M> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: 'static> Copy for ToastController<M> {}

impl<M: 'static> PartialEq for ToastController<M> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.queue == other.queue
    }
}

impl<M: 'static> Eq for ToastController<M> {}

impl<M: 'static> ToastController<M> {
    /// Creates a new [`ToastController`] keeping at most `max_visible` active toasts.
    #[must_use]
    pub fn new(max_visible: usize) -> Self {
        Self {
            queue: LocalSignal::new(ToastQueue::new(max_visible)),
        }
    }

    /// Enqueues a toast with explicit `duration_ms` and metadata `meta`, returning its ID.
    pub fn push_with_meta(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
        meta: M,
    ) -> u64 {
        self.queue
            .with_mut(|q| q.push_record(title, description, priority, duration_ms, meta))
    }

    /// Dismisses the toast with `id`; returns `true` if found.
    pub fn dismiss(&self, id: u64) -> bool {
        self.queue.with_mut(|q| q.dismiss(id))
    }

    /// Clears all queued toasts.
    pub fn clear(&self) {
        self.queue.with_mut(ToastQueue::clear);
    }

    /// Advances auto-dismiss timers by `dt_ms` (no-op while paused) and returns expired IDs.
    pub fn tick(&self, dt_ms: u64) -> Vec<u64> {
        self.queue.with_mut(|q| q.tick(dt_ms))
    }

    /// Snapshot of currently active toasts (subscribing reactively to queue changes).
    #[must_use]
    pub fn items(&self) -> Vec<ToastRecord<M>>
    where
        M: Clone,
    {
        self.queue.with(|q| q.items().to_vec())
    }

    /// Returns the number of currently active toasts (subscribing reactively).
    #[inline]
    pub fn len(&self) -> usize {
        self.queue.with(ToastQueue::len)
    }

    /// Returns `true` when no toasts are currently active (subscribing reactively).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.queue.with(ToastQueue::is_empty)
    }

    /// Whether auto-dismiss timers are currently paused (e.g. pointer hovering viewport).
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.queue.with(ToastQueue::is_paused)
    }

    /// Returns `true` while the controller's reactive storage is still mounted.
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.queue.is_alive()
    }

    /// Updates pause state without bumping subscribers if unchanged.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        if !self.queue.is_alive() {
            return;
        }
        let already = untrack(|| self.queue.with(ToastQueue::is_paused));
        if already != paused {
            self.queue.with_mut(|q| q.set_paused(paused));
        }
    }
}

impl ToastController<()> {
    /// Pushes a headless toast with explicit `duration_ms` (`None` = sticky) and returns its ID.
    pub fn push(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
        duration_ms: Option<u64>,
    ) -> u64 {
        self.push_with_meta(title, description, priority, duration_ms, ())
    }

    /// Pushes a headless toast with [`DEFAULT_TOAST_DURATION_MS`] auto-dismiss and returns its ID.
    pub fn push_default(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        priority: ToastPriority,
    ) -> u64 {
        self.push(title, description, priority, Some(DEFAULT_TOAST_DURATION_MS))
    }
}

/// Returns the nearest enclosing [`ToastController`], if mounted inside a [`Provider`].
#[inline]
pub fn use_toast_controller() -> Option<ToastController> {
    try_use_context::<ToastController>()
}

/// Root provider installing a [`ToastController`] in context.
#[component]
pub fn Provider(
    #[prop(default = 5)] max_visible: usize,
    children: AnyView,
) -> impl View {
    provide_context(ToastController::<()>::new(max_visible));
    children
}

#[derive(Clone)]
struct ToastViewportPauseTracker {
    hovered: Rc<Cell<bool>>,
    focus_count: Rc<Cell<u32>>,
    sync: Rc<dyn Fn(bool)>,
}

impl ToastViewportPauseTracker {
    fn set_hovered(&self, hovered: bool) {
        self.hovered.set(hovered);
        (self.sync)(hovered || self.focus_count.get() > 0);
    }

    fn on_focus(&self) {
        self.focus_count.set(self.focus_count.get().saturating_add(1));
        (self.sync)(true);
    }

    fn on_blur(&self) {
        self.focus_count.set(self.focus_count.get().saturating_sub(1));
        (self.sync)(self.hovered.get() || self.focus_count.get() > 0);
    }

    fn reset(&self) {
        self.hovered.set(false);
        self.focus_count.set(0);
        (self.sync)(false);
    }
}

fn push_focus_pause_modifiers(mods: &mut ModifierList) {
    if let Some(tracker) = try_use_context::<ToastViewportPauseTracker>() {
        let t_focus = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| t_focus.on_focus()),
        }));
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Blur,
            listener: Rc::new(move |_| tracker.on_blur()),
        }));
    }
}

/// Top-layer region hosting active toasts (`OverlayLayer::Popover`, `OverlayFlags::MANUAL`, plus
/// `OverlayFlags::OPEN` whenever `open` is `true` or the enclosing [`ToastController`] is non-empty).
///
/// Automatically pauses auto-dismiss timers while a pointer hovers the viewport (`PointerEnter` /
/// `PointerLeave`) or keyboard focus sits within the viewport or its toasts (`Focus` / `Blur`),
/// and resets `paused` to `false` when unmounted so future toasts never stick.
#[component]
pub fn Viewport(
    #[prop(default)] open: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_pause_change: Option<Callback<bool>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let open_copy = open.into_copy();
    let nv_copy = nv_style.into_copy();
    let mut mods = ModifierList::new();

    let is_open = Prop::Derived(Box::new(move || {
        open_copy
            .get()
            .unwrap_or_else(|| ctrl.map_or(true, |c| !c.is_empty()))
    }));

    // Mount in the top-layer manual popover overlay so toasts float above content without
    // hijacking Escape or light-dismiss from modals/popovers.
    mods.push(AnyModifier::new(table_effect(
        is_open,
        move |tx, node, &active| {
            let flags = if active {
                OverlayFlags::OPEN | OverlayFlags::MANUAL
            } else {
                OverlayFlags::MANUAL
            };
            tx.edit::<Overlay>(node)
                .layer(OverlayLayer::Popover)
                .options(flags);
            #[cfg(feature = "web-html")]
            {
                use nativeview_web_html::{HtmlSemantics, PopoverMode};
                tx.edit::<HtmlSemantics>(node)
                    .popover(Some(PopoverMode::Manual))
                    .data_nv_open(active);
            }
        },
    )));

    if on_pause_change.is_some() || ctrl.is_some() {
        let sync: Rc<dyn Fn(bool)> = Rc::new(move |paused| {
            if let Some(cb) = on_pause_change {
                let _ = cb.try_call(paused);
            } else if let Some(c) = ctrl {
                c.set_paused(paused);
            }
        });
        let tracker = ToastViewportPauseTracker {
            hovered: Rc::new(Cell::new(false)),
            focus_count: Rc::new(Cell::new(0)),
            sync,
        };
        provide_context(tracker.clone());

        let t_enter = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerEnter,
            listener: Rc::new(move |_| t_enter.set_hovered(true)),
        }));
        let t_leave = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerLeave,
            listener: Rc::new(move |_| t_leave.set_hovered(false)),
        }));
        let t_focus = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| t_focus.on_focus()),
        }));
        let t_blur = tracker.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Blur,
            listener: Rc::new(move |_| t_blur.on_blur()),
        }));
        on_cleanup(move || {
            tracker.reset();
        });
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("toast-viewport")
        .aria(AriaProps::new().role(AriaRole::Region).label(accessibility_label))
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Single toast item container emitting `status`/`polite` or `alert`/`assertive` ARIA semantics.
#[component]
pub fn Root(
    #[prop(default)] priority: ToastPriority,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let (role, live) = match priority {
        ToastPriority::Polite => (AriaRole::Status, AriaLive::Polite),
        ToastPriority::Assertive => (AriaRole::Alert, AriaLive::Assertive),
    };
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("toast-root")
        .aria(AriaProps::new().role(role).live(live))
        .class(class)
        .with(mods);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Toast title slot (`data-slot="toast-title"`).
#[component]
pub fn Title(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new().data_slot("toast-title").class(class).child(children)
}

/// Toast description slot (`data-slot="toast-description"`).
#[component]
pub fn Description(#[prop(default)] class: Prop<StyleSpec>, children: AnyView) -> impl View {
    Node::new()
        .data_slot("toast-description")
        .class(class)
        .child(children)
}

/// Interactive action button inside a toast (e.g. `"Undo"` or `"Retry"`).
///
/// Invokes `on_action` on press and, when `dismiss_on_press` is `true` and `toast_id` is `Some`,
/// dismisses the toast via `on_dismiss` or the enclosing [`ToastController`].
#[component]
pub fn Action(
    #[prop(optional, strip_option)] toast_id: Option<u64>,
    #[prop(default = true)] dismiss_on_press: bool,
    #[prop(optional, strip_option, into)] on_action: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<u64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let on_press = Callback::new(move |()| {
        if let Some(cb) = on_action {
            let _ = cb.try_call(());
        }
        if dismiss_on_press
            && let Some(id) = toast_id
        {
            if let Some(cb) = on_dismiss {
                let _ = cb.try_call(id);
            } else if let Some(c) = ctrl {
                let _ = c.dismiss(id);
            }
        }
    });
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    Pressable::builder()
        .test_id(test_id)
        .data_slot("toast-action")
        .accessibility_label(accessibility_label)
        .on_press(on_press)
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children)
        .build()
}

/// Toast close button dismissing `toast_id` from `on_dismiss` or the enclosing [`ToastController`].
#[component]
pub fn Close(
    toast_id: u64,
    #[prop(optional, strip_option, into)] on_dismiss: Option<Callback<u64>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctrl = use_toast_controller();
    let on_press = if let Some(cb) = on_dismiss {
        Some(Callback::new(move |()| {
            let _ = cb.try_call(toast_id);
        }))
    } else {
        ctrl.map(|c| {
            Callback::new(move |()| {
                let _ = c.dismiss(toast_id);
            })
        })
    };
    let mut mods = ModifierList::new();
    push_focus_pause_modifiers(&mut mods);
    mods.extend_list(with);
    let mut b = Pressable::builder()
        .test_id(test_id)
        .data_slot("toast-close")
        .accessibility_label(accessibility_label)
        .class(class)
        .nv_style(nv_style)
        .with(mods)
        .children(children);
    if let Some(cb) = on_press {
        b = b.on_press(cb);
    }
    b.build()
}

#[cfg(test)]
mod tests;
