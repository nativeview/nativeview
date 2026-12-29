//! Perceived-speed [`Link`] navigation element supporting [`LinkActivation::OnClick`] and
//! [`LinkActivation::OnPointerDown`], [`PrefetchStrategy::OnPress`], drag-off & `PointerCancel`
//! safety, and Web modifier-click / secondary-button passthrough.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, ValidatedEvent, NV_POINTER_TYPE_TOUCH};
#[cfg(feature = "devtools")]
use nativeview_reactive::on_cleanup;
use nativeview_reactive::{current_scope_id, try_use_context, Memo};
use nativeview_linking::LinkValue;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, Interaction};
use nativeview_view::{table_effect, table_fn, AnyView, AriaProps, ChildTarget, IntoProp, MountCx, Node, View};

#[cfg(feature = "devtools")]
use crate::devtools::{track_router_node, untrack_router_node, RouterNodeKind};
use crate::query::QueryParams;
use crate::route::{LinkActivation, PrefetchStrategy, Routable};
use crate::stack::HistoryMode;

use super::back::try_use_back_gesture_state;
use super::nav::{try_use_route_scope, use_focus_effect, Destination};
use super::prefetch::RouterPrefetch;

/// Maximum pointer travel (dp) before a touch `OnPointerDown` press is treated as a drag-off.
const LINK_DRAG_SLOP_DP: f32 = 10.0;
/// Maximum elapsed window (us) during which a pointer-down suppression/cancellation applies to its
/// trailing synthetic `Press` event (ensures later keyboard `Enter` presses are never swallowed).
const POINTER_PRESS_SUPPRESS_WINDOW_US: u64 = 750_000;

#[inline]
fn is_primary_unmodified(ev: &ValidatedEvent<'_>) -> bool {
    ev.pointer_button() == 0
        && !ev.meta()
        && !ev.ctrl()
        && !ev.shift()
        && !ev.alt()
        && !ev.is_composing()
}

/// Returns `true` for keyboard or accessibility `Press` events (`UIEvent.detail == 0` in
/// `payload[2]`, distinct from real pointer clicks where hosts emit `detail >= 1`), even when
/// non-zero element-center coordinates are provided.
#[inline]
fn is_non_pointer_press(ev: &ValidatedEvent<'_>) -> bool {
    ev.payload_u32(2) == 0
}

#[derive(Clone, Copy, Default)]
struct LinkPointerState {
    armed: bool,
    pointer_id: u32,
    start_x: f32,
    start_y: f32,
    cancelled: bool,
    cancelled_ts_us: u64,
    suppress_next_press: bool,
    suppress_ts_us: u64,
    bounds: (f32, f32, f32, f32),
}

impl LinkPointerState {
    fn clear_pointer(&mut self) {
        self.armed = false;
        self.cancelled = false;
        self.suppress_next_press = false;
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        let (bx, by, bw, bh) = self.bounds;
        if bw <= 0.0 || bh <= 0.0 {
            return true;
        }
        x >= bx && x <= bx + bw && y >= by && y <= by + bh
    }

    fn dragged_off(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return true;
        }
        let dx = x - self.start_x;
        let dy = y - self.start_y;
        (dx * dx + dy * dy) > (LINK_DRAG_SLOP_DP * LINK_DRAG_SLOP_DP) || !self.contains(x, y)
    }
}

/// Navigation link to a route.
///
/// On the web it is an `<a href>` (with `nativeview-linking-web` installed on the backend): it can
/// be opened in a new tab with a middle or Cmd/Ctrl click, copied from the context menu, and is
/// found by crawlers. A plain click stays in the app. Assistive technology hears that it is a link,
/// and whether it leads to the current page.
///
/// Supports perceived-speed activation via [`Self::activation`] (`LinkActivation::OnPointerDown`)
/// and [`Self::prefetch_strategy`] (`PrefetchStrategy::OnPress`) while preserving drag-off,
/// `PointerCancel`, secondary-button, and `Cmd`/`Ctrl`/`Shift`/`Alt` modifier-click semantics.
pub struct Link<R: Routable> {
    to: R,
    replace: bool,
    modal: bool,
    exact: bool,
    activation: LinkActivation,
    prefetch_strategy: Option<PrefetchStrategy>,
    intent: Option<Box<dyn Fn(nativeview_reactive::ScopeId, R)>>,
    style: Option<Box<dyn FnOnce(Node) -> Node>>,
    test_id: Option<String>,
    accessibility_label: Option<String>,
    accessibility_hint: Option<String>,
    child: AnyView,
}

impl<R: Routable> Link<R> {
    /// Creates a link pushing `to` on press with content `child`.
    pub fn new<V: View + 'static>(to: R, child: V) -> Self {
        Self {
            to,
            replace: false,
            modal: false,
            exact: false,
            activation: LinkActivation::OnClick,
            prefetch_strategy: None,
            intent: None,
            style: None,
            test_id: None,
            accessibility_label: None,
            accessibility_hint: None,
            child: AnyView::new(child),
        }
    }

    /// Configures link activation timing ([`LinkActivation::OnClick`] or
    /// [`LinkActivation::OnPointerDown`]).
    #[inline]
    pub fn activation(mut self, activation: LinkActivation) -> Self {
        self.activation = activation;
        self
    }

    /// Overrides the [`PrefetchStrategy`] (`None`, `Intent`, `Hover`, `PointerDown`, `OnPress`, or
    /// `Viewport`) for this link. Defaults to [`Routable::prefetch_strategy`] (`Intent`).
    #[inline]
    pub fn prefetch_strategy(mut self, strategy: PrefetchStrategy) -> Self {
        self.prefetch_strategy = Some(strategy);
        self
    }

    /// Warm route data on pointer entry or press, including the first touch.
    /// Return the future that calls `QueryClient::prefetch` for this destination.
    /// Repeated events share the in-flight task, which ends with the link's scope.
    pub fn prefetch(mut self, load: impl AsyncFn(R) + 'static) -> Self {
        let load = Rc::new(load);
        let task = Cell::new(None::<nativeview_reactive::Task>);
        self.intent = Some(Box::new(move |owner, route| {
            if !task.get().is_some_and(|t| t.is_alive()) {
                let load = load.clone();
                task.set(nativeview_reactive::spawn_in_scope(owner, async move {
                    load(route).await
                }));
            }
        }));
        self
    }

    /// When `true`, replaces the current history entry instead of pushing.
    #[inline]
    pub fn replace(mut self, replace: bool) -> Self {
        self.replace = replace;
        self
    }

    /// When `true`, opens `to` on the modal overlay stack instead of the main stack.
    #[inline]
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// A link is announced as the current one when it leads to the page shown, whatever is selected
    /// or open there. When `true`, only if everything in its address is the same: for links that are
    /// the tabs of one page.
    #[inline]
    pub fn exact(mut self, exact: bool) -> Self {
        self.exact = exact;
        self
    }

    /// Applies a static or reactive [`TypedStyle`] to the link node.
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M> + 'static) -> Self {
        self.style = Some(Box::new(move |node| node.style(style)));
        self
    }

    /// Attaches a test identifier (`test_id`) for headless/E2E queries.
    #[inline]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Sets the accessible label for links whose content does not say where they lead, like an icon.
    #[inline]
    pub fn accessibility_label(mut self, label: impl Into<String>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Overrides the accessible hint exposed to screen readers.
    #[inline]
    pub fn accessibility_hint(mut self, hint: impl Into<String>) -> Self {
        self.accessibility_hint = Some(hint.into());
        self
    }
}

/// Whether `current` is the place `link` leads to: the same views, with every parameter of the link.
fn leads_to_current<R: Routable>(link: &R, current: &R) -> bool {
    if link.view_paths() != current.view_paths() {
        return false;
    }
    let (link, current) = (link.to_path(), current.to_path());
    let (Ok((_, link)), Ok((_, current))) =
        (QueryParams::from_uri(&link), QueryParams::from_uri(&current))
    else {
        return false;
    };
    link.iter()
        .all(|pair| current.iter().any(|other| other == pair))
}

#[cfg(feature = "devtools")]
struct TrackLinkNodeView<V> {
    target_path: Option<String>,
    inner: V,
}

#[cfg(feature = "devtools")]
impl<V: View> View for TrackLinkNodeView<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut captured = None;
        target.capture_first_node(&mut captured, |sub| {
            self.inner.mount(cx, sub);
        });
        if let Some(node) = captured {
            track_router_node(node, RouterNodeKind::Link, self.target_path);
            on_cleanup(move || untrack_router_node(node));
        }
    }
}

impl<R: Routable> View for Link<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = try_use_route_scope::<R>() else {
            return;
        };
        let linked = self.to.clone();
        let href = Memo::new(move || scope.ops().map_or_else(String::new, |ops| ops.href(&linked)));
        #[cfg(feature = "devtools")]
        let tracked_href = self.to.to_path();
        let to = match (self.modal, self.replace) {
            (true, _) => Destination::Modal,
            (false, true) => Destination::History(HistoryMode::Replace),
            (false, false) => Destination::History(HistoryMode::Push),
        };
        let (destination, exact) = (self.to.clone(), self.exact);
        let current = Memo::new(move || {
            scope
                .entry
                .with(|e| {
                    if exact {
                        destination == e.route
                    } else {
                        leads_to_current(&destination, &e.route)
                    }
                })
                .then_some(AriaCurrent::Page)
        });
        let chunk = self.to.split_chunk_id();
        let strategy = self
            .prefetch_strategy
            .unwrap_or_else(|| self.to.prefetch_strategy());
        let router_prefetch = try_use_context::<RouterPrefetch<R>>();
        let has_router_prefetch = router_prefetch.as_ref().is_some_and(RouterPrefetch::has_handler);
        let intent: Option<Rc<dyn Fn()>> = (strategy != PrefetchStrategy::None
            && (chunk.is_some() || self.intent.is_some() || has_router_prefetch))
            .then(|| {
                let route = self.to.clone();
                let owner = current_scope_id();
                Rc::new(move || {
                    if let Some(rp) = &router_prefetch {
                        rp.prefetch(&route);
                    } else if let Some(id) = chunk {
                        nativeview_view::prefetch_split_chunk(id);
                    }
                    if let Some(load) = &self.intent {
                        load(owner, route.clone());
                    }
                }) as Rc<dyn Fn()>
            });

        let activation = self.activation;
        let ptr_state = Rc::new(Cell::new(LinkPointerState::default()));
        let route_for_press = self.to.clone();
        let route_for_down = self.to.clone();
        let route_for_up = self.to;

        let mut aria = AriaProps::new().role(AriaRole::Link).current(current);
        if let Some(label) = self.accessibility_label {
            aria = aria.label(label);
        }
        if let Some(hint) = self.accessibility_hint {
            aria = aria.hint(hint);
        }

        let ps_press = Rc::clone(&ptr_state);
        let ps_blur = Rc::clone(&ptr_state);
        let ps_focus = Rc::clone(&ptr_state);
        // Clear pointer-only flags synchronously on screen blur BEFORE `KeepStack`/`KeepTabs`
        // suspends `route_scope`, so rapid OnPointerDown -> pop() -> Press never drops a press.
        use_focus_effect(move || {
            let ps_on_blur = Rc::clone(&ps_focus);
            move || {
                let mut st = ps_on_blur.get();
                st.clear_pointer();
                ps_on_blur.set(st);
            }
        });
        let mut node = Node::new()
            .aria(aria)
            .with(table_fn(move |tx, node| {
                tx.edit::<Interaction>(node).focusable(true);
            }))
            .with(table_effect(href, |tx, node, href: &String| {
                LinkValue::new(href.as_str()).write(tx, node)
            }))
            .on_blur(move |_| {
                let mut st = ps_blur.get();
                st.clear_pointer();
                ps_blur.set(st);
            })
            .on_press(move |ev_cx| {
                let ev = ev_cx.event();
                let mut st = ps_press.get();
                let non_pointer = is_non_pointer_press(ev);
                let ts = ev.timestamp().0;
                let within_suppress = st.suppress_next_press
                    && !non_pointer
                    && ts.saturating_sub(st.suppress_ts_us) <= POINTER_PRESS_SUPPRESS_WINDOW_US;
                let within_cancel = st.cancelled
                    && !non_pointer
                    && ts.saturating_sub(st.cancelled_ts_us) <= POINTER_PRESS_SUPPRESS_WINDOW_US;
                st.clear_pointer();
                ps_press.set(st);
                if within_suppress || within_cancel || !is_primary_unmodified(ev) {
                    return;
                }
                if let Some(ops) = scope.ops() {
                    let _ = ops.navigate(route_for_press.clone(), to);
                }
            })
            .child(self.child);

        // Track link bounds & Viewport prefetch when needed.
        let needs_pointer_down = activation == LinkActivation::OnPointerDown
            || matches!(
                strategy,
                PrefetchStrategy::Intent | PrefetchStrategy::PointerDown | PrefetchStrategy::OnPress
            );
        let needs_bounds = activation == LinkActivation::OnPointerDown
            || strategy == PrefetchStrategy::Viewport;

        if needs_bounds {
            let ps_layout = Rc::clone(&ptr_state);
            let viewport_intent = (strategy == PrefetchStrategy::Viewport)
                .then(|| intent.clone())
                .flatten();
            let fired = Cell::new(false);
            let gesture = try_use_back_gesture_state();
            node = node.on_layout(move |ev_cx| {
                let ev = ev_cx.event();
                let mut st = ps_layout.get();
                st.bounds = (ev.x(), ev.y(), ev.width(), ev.height());
                ps_layout.set(st);
                if let Some(ref run_intent) = viewport_intent {
                    if fired.get() || ev.width() <= 0.0 || ev.height() <= 0.0 {
                        return;
                    }
                    if let Some(g) = gesture {
                        let (vx, vy, vw, vh) = g.viewport_rect();
                        if vw > 0.0 && (ev.x() + ev.width() <= vx || ev.x() >= vx + vw) {
                            return;
                        }
                        if vh > 0.0 && (ev.y() + ev.height() <= vy || ev.y() >= vy + vh) {
                            return;
                        }
                    }
                    fired.set(true);
                    run_intent();
                }
            });
        }

        if let Some(ref run_intent) = intent
            && matches!(strategy, PrefetchStrategy::Intent | PrefetchStrategy::Hover)
        {
            let enter = Rc::clone(run_intent);
            let focus = Rc::clone(run_intent);
            node = node
                .on_focus(move |_| focus())
                .on_pointer(InteractionEvent::PointerEnter, move |_| enter());
        }

        if needs_pointer_down {
            let ps_down = Rc::clone(&ptr_state);
            let down_intent = intent.clone();
            let preload_on_press_strategy = strategy == PrefetchStrategy::OnPress;
            node = node.on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
                let ev = ev_cx.event();
                if !is_primary_unmodified(ev) {
                    // Never taint `cancelled`: `on_press` already filters modified/secondary clicks
                    // while leaving subsequent keyboard `Enter` presses unaffected.
                    let mut st = ps_down.get();
                    st.clear_pointer();
                    ps_down.set(st);
                    return;
                }
                if let Some(ref run_intent) = down_intent {
                    run_intent();
                }
                let immediate_mouse_nav = activation == LinkActivation::OnPointerDown
                    && ev.pointer_type() != NV_POINTER_TYPE_TOUCH;
                if !immediate_mouse_nav
                    && (activation == LinkActivation::OnPointerDown || preload_on_press_strategy)
                    && let Some(ops) = scope.ops()
                {
                    ops.preload(route_for_down.clone());
                }
                let mut st = ps_down.get();
                st.pointer_id = ev.pointer_id();
                st.start_x = ev.x();
                st.start_y = ev.y();
                st.cancelled = false;
                if immediate_mouse_nav {
                    // Mouse / Pen: perceived-speed immediate navigation on PointerDown,
                    // suppressing the trailing pointer Press so it never double-navigates.
                    st.armed = false;
                    st.suppress_next_press = true;
                    st.suppress_ts_us = ev.timestamp().0;
                    ps_down.set(st);
                    if let Some(ops) = scope.ops() {
                        let _ = ops.navigate(route_for_down.clone(), to);
                    }
                    return;
                } else if activation == LinkActivation::OnPointerDown {
                    // Touch: arm so drag-off / scroll / PointerCancel cancel cleanly; commit on
                    // PointerUp with zero click delay.
                    st.armed = true;
                    st.suppress_next_press = false;
                } else {
                    // Default `LinkActivation::OnClick`: keep pointer-down purely for prefetching
                    // without applying touch drag-slop cancellation to normal mouse clicks.
                    st.armed = false;
                    st.suppress_next_press = false;
                }
                ps_down.set(st);
            });

            if activation == LinkActivation::OnPointerDown {
                let ps_move = Rc::clone(&ptr_state);
                node = node.on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
                    let ev = ev_cx.event();
                    let mut st = ps_move.get();
                    if st.armed
                        && st.pointer_id == ev.pointer_id()
                        && st.dragged_off(ev.x(), ev.y())
                    {
                        st.armed = false;
                        st.cancelled = true;
                        st.cancelled_ts_us = ev.timestamp().0;
                        ps_move.set(st);
                    }
                });

                let ps_leave = Rc::clone(&ptr_state);
                node = node.on_pointer(InteractionEvent::PointerLeave, move |ev_cx| {
                    let ev = ev_cx.event();
                    let mut st = ps_leave.get();
                    if st.pointer_id == ev.pointer_id() && (st.armed || st.suppress_next_press) {
                        if st.armed {
                            st.cancelled = true;
                            st.cancelled_ts_us = ev.timestamp().0;
                        }
                        st.armed = false;
                        st.suppress_next_press = false;
                        ps_leave.set(st);
                    }
                });

                let ps_cancel = Rc::clone(&ptr_state);
                node = node.on_pointer(InteractionEvent::PointerCancel, move |ev_cx| {
                    let ev = ev_cx.event();
                    let mut st = ps_cancel.get();
                    if st.pointer_id == ev.pointer_id() && (st.armed || st.suppress_next_press) {
                        if st.armed {
                            st.cancelled = true;
                            st.cancelled_ts_us = ev.timestamp().0;
                        }
                        st.armed = false;
                        st.suppress_next_press = false;
                        ps_cancel.set(st);
                    }
                });

                let ps_up = Rc::clone(&ptr_state);
                node = node.on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
                    let ev = ev_cx.event();
                    let mut st = ps_up.get();
                    if !st.armed || st.pointer_id != ev.pointer_id() {
                        return;
                    }
                    st.armed = false;
                    let dragged = st.dragged_off(ev.x(), ev.y());
                    if dragged || st.cancelled || !is_primary_unmodified(ev) {
                        st.cancelled = true;
                        st.cancelled_ts_us = ev.timestamp().0;
                        ps_up.set(st);
                        return;
                    }
                    st.suppress_next_press = true;
                    st.suppress_ts_us = ev.timestamp().0;
                    ps_up.set(st);
                    if let Some(ops) = scope.ops() {
                        let _ = ops.navigate(route_for_up.clone(), to);
                    }
                });
            }
        }

        if let Some(tid) = self.test_id {
            node = node.test_id(tid);
        }
        if let Some(style) = self.style {
            node = style(node);
        }
        #[cfg(feature = "devtools")]
        {
            TrackLinkNodeView {
                target_path: Some(tracked_href),
                inner: node,
            }
            .mount(cx, target);
        }
        #[cfg(not(feature = "devtools"))]
        {
            node.mount(cx, target);
        }
    }
}
