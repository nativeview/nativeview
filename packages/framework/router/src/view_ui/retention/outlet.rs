//! [`RetainedOutlet`]: route outlet on the shared [`RetainSet`] core supporting every
//! [`RetentionPolicy`], `Routable::keep_alive()`, OS memory-pressure eviction, and interactive
//! edge-swipe underlays.
//!
//! Slots are keyed by view ([`RouteEntry::views`]), not by history entry: going to an entry of the
//! view that is shown already only tells the view its new route.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, create_keyed_child_scope,
    current_scope_id, in_scope, provide_context_in_scope, untrack, with_scope_snapshot,
    LocalSignal, ScopeId,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, FocusRequestToken, HeroTransitionMode, Interaction, PointerEvents,
    SharedTransitionRole,
};
use nativeview_view::{
    with_mount_cx, AnyView, AriaProps, ChildTarget, KeepAlive, Modifier, MountCx, Node,
    RegionChild, RegionId, RetainSet, RetainSlot, ScrollMemory, View,
};

use crate::route::{Routable, RoutePresentation};
use crate::stack::{RouteEntry, ViewId};

use super::slide::{slot_style, underlay_scrim, SlotDisplayMode};
use super::{RetentionPolicy, ScreenBoundaries};
use crate::view_ui::back::BackGestureState;
use crate::view_ui::hero_transition::{host_supports_native_zoom, ReactiveSharedTransition, ZoomSlotContext};
use crate::view_ui::nav::{CurrentView, RouteOps, RouteScope, ScrollHistory};
use crate::view_ui::RouteRenderer;

struct MountedSlot<R: Routable> {
    view: ViewId,
    route: RouteScope<R>,
    scroll: ScrollMemory,
    wrapper_scope: ScopeId,
    route_scope: ScopeId,
    region: RegionId,
    mode: LocalSignal<SlotDisplayMode>,
    zoom_slot: ZoomSlotContext,
    pause: bool,
    ephemeral_underlay: bool,
}

impl<R: Routable> RetainSlot for MountedSlot<R> {
    fn scope(&self) -> ScopeId {
        self.route_scope
    }

    fn owner_scope(&self) -> ScopeId {
        self.wrapper_scope
    }

    fn region(&self) -> RegionId {
        self.region
    }

    fn suspend_when_hidden(&self) -> bool {
        self.pause
    }

    fn set_hidden(&self, hidden: bool) {
        self.mode.set(if hidden {
            SlotDisplayMode::Suspended
        } else {
            SlotDisplayMode::Active
        });
    }
}

/// Where an outlet gets its screens from: the history of the router, or the nested part of the
/// screen it stands in.
#[derive(Clone)]
pub(crate) struct OutletSource<R: Routable> {
    /// The entry to show, tracked. `None` keeps what is shown.
    pub(crate) entry: Rc<dyn Fn() -> Option<RouteEntry<R>>>,
    /// The entry Back leads to.
    pub(crate) previous: Rc<dyn Fn() -> Option<RouteEntry<R>>>,
    /// Views `KeepTabs` keeps.
    pub(crate) tab_views: Rc<dyn Fn() -> Vec<ViewId>>,
    /// What the screen of a view can do.
    pub(crate) ops_for: Rc<dyn Fn(ViewId) -> Rc<dyn RouteOps<R>>>,
    /// Offsets per history entry; kept by the outermost outlet for everything inside.
    pub(crate) scroll: Option<ScrollHistory>,
}

impl<R: Routable> OutletSource<R> {
    /// Runs `show`, which brings the view of `entry` up, and moves scroll offsets along: the entry
    /// left keeps its own, the entry reached gets back those it was left with.
    fn change_entry(
        &self,
        entry: &RouteEntry<R>,
        show: impl FnOnce(Option<&[nativeview_view::ScrollPosition]>) -> Option<ScrollMemory>,
    ) {
        let Some(scroll) = self.scroll.as_ref().filter(|s| !s.is_shown(entry.state_key())) else {
            show(None);
            return;
        };
        scroll.leave();
        let positions = scroll.of(entry.state_key());
        if let Some(memory) = show(positions.as_deref()) {
            if let Some(positions) = positions {
                memory.restore(&positions);
            }
            scroll.enter(entry.state_key(), &memory);
        }
    }
}

/// How an outlet builds a screen.
#[derive(Clone)]
pub(crate) struct ScreenBuilder<R: Routable> {
    pub(crate) renderer: RouteRenderer<R>,
    pub(crate) boundaries: ScreenBoundaries,
    pub(crate) wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> ScreenBuilder<R> {
    /// Mounts the screen of `entry` inside `scope`, resuming `snapshot` when present.
    #[allow(clippy::too_many_arguments)]
    fn mount(
        &self,
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        scope: ScopeId,
        entry: &RouteEntry<R>,
        route: RouteScope<R>,
        scroll: Option<&ScrollMemory>,
        snapshot: Option<&[u8]>,
    ) {
        provide_context_in_scope(scope, route);
        provide_context_in_scope(scope, CurrentView(entry.views[0]));
        if let Some(scroll) = scroll {
            provide_context_in_scope(scope, scroll.clone());
        }
        let (renderer, shown) = (self.renderer.clone(), entry.route.clone());
        let wrap = self.wrap_devtools;
        // Built inside of the scope: its signals and hooks belong to the screen.
        let mount = || {
            let screen = move || wrap(&shown, renderer.render(&shown));
            self.boundaries.wrap(screen).mount(cx, target);
        };
        match snapshot {
            Some(bytes) => {
                let _ = with_scope_snapshot(scope, bytes, mount);
            }
            None => in_scope(scope, mount),
        }
    }
}

/// Outlet view supporting every [`RetentionPolicy`] and optional interactive edge-swipe-back
/// underlay presentation without double-mounting screens.
pub(crate) struct RetainedOutlet<R: Routable> {
    pub(crate) source: OutletSource<R>,
    pub(crate) screens: ScreenBuilder<R>,
    pub(crate) policy: RetentionPolicy,
    /// Wraps the slots in the container that recognizes the edge swipe.
    pub(crate) edge_swipe: Option<Rc<dyn Fn(AnyView) -> AnyView>>,
    pub(crate) gesture: BackGestureState,
}

impl<R: Routable> View for RetainedOutlet<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let gesture = self.gesture;
        let slots_view = RetainedStackSlots {
            width: gesture.measured,
            height: gesture.measured_height,
            outlet_scope: current_scope_id(),
            source: self.source,
            screens: self.screens,
            policy: self.policy,
            gesture,
        };
        match self.edge_swipe {
            Some(wrap) => wrap(AnyView::new(slots_view)).mount(cx, target),
            None => Node::new()
                .style(TypedStyle::new().position_relative().overflow(nativeview_tables::tables::Overflow::Hidden).width_pct(100.0).height_pct(100.0))
                .on_layout(move |cx| {
                    let event = cx.event();
                    gesture.set_viewport_rect(event.x(), event.y(), event.width(), event.height());
                })
                .child(slots_view)
                .mount(cx, target),
        }
    }
}

struct RetainedStackSlots<R: Routable> {
    width: LocalSignal<f32>,
    height: LocalSignal<f32>,
    outlet_scope: ScopeId,
    source: OutletSource<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    gesture: BackGestureState,
}

impl<R: Routable> View for RetainedStackSlots<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let outlet_scope = self.outlet_scope;
        let source = self.source;
        let mut st = StackSlots {
            token_palette: target.token_palette(),
            container: target.push_group(cx),
            outlet_scope,
            source: source.clone(),
            screens: self.screens,
            policy: self.policy,
            motion: super::slide::Motion::new(self.gesture, self.width, self.height),
            shown: Vec::with_capacity(2),
            hidden: RetainSet::new(outlet_scope, self.policy.retain_policy()),
            order: Vec::new(),
        };

        create_effect_with_payload_in_scope(outlet_scope, move |payload| {
            let Some(active) = (source.entry)() else { return };
            let pressure = st.hidden.track_pressure();
            let native_zoom = host_supports_native_zoom();
            // Subscribe to the active slot's claimed zoom tag (if already mounted) so pushing a
            // route with a matching Hero reveals its source route underneath as `ZoomUnderlay`.
            let active_has_zoom = native_zoom && st.zoom_tag_of(&active);
            // Back within the view that is shown already has nothing to reveal underneath.
            let previous = (source.previous)().filter(|p| p.views[0] != active.views[0]);
            let old = st.shown.iter().find(|s| {
                matches!(
                    s.mode.peek(),
                    SlotDisplayMode::Active | SlotDisplayMode::SplitDetail { .. }
                )
            });
            let active_pres = active.route.presentation();
            st.motion.slide.gesture.set_presentation(active_pres);
            let old_pres = old.map(|s| s.route.entry.peek().route.presentation());
            let zoom = active_has_zoom || (native_zoom && old.is_some_and(|s| s.zoom_slot.tag().is_some()));
            let split_wide = !zoom && st.motion.is_split_wide(active_pres, previous.is_some());
            let rtl = st.motion.is_rtl();
            let motion = st.motion.update(
                old.map(|s| s.view),
                active.views[0],
                previous.as_ref().map(|p| p.views[0]),
                active_pres,
                old_pres,
                zoom,
            );
            let active_mode = if split_wide {
                SlotDisplayMode::SplitDetail { rtl }
            } else {
                SlotDisplayMode::Active
            };
            let is_modal_pres = matches!(
                active_pres,
                RoutePresentation::Sheet | RoutePresentation::Drawer
            );
            let underlay = if split_wide {
                previous.clone().map(|p| (p, SlotDisplayMode::SplitPrimary { rtl }))
            } else if let Some((view, departing)) = motion {
                let mode = if departing { SlotDisplayMode::Departing } else { SlotDisplayMode::SwipeUnderlay };
                st.shown.iter().find(|s| s.view == view).map(|s| s.route.entry.peek())
                    .or_else(|| previous.clone().filter(|p| p.views[0] == view))
                    .map(|entry| (entry, mode))
            } else if active_has_zoom {
                previous.clone().map(|p| (p, SlotDisplayMode::ZoomUnderlay))
            } else if is_modal_pres {
                previous.clone().map(|p| (p, SlotDisplayMode::Backdrop))
            } else {
                None
            };
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    st.reconcile(cx, &active, active_mode, underlay);
                    // If the active slot was just mounted on this pass and its Hero immediately
                    // claimed a zoom tag, ensure the previous route is revealed on the same commit.
                    if native_zoom
                        && !active_has_zoom
                        && st.zoom_tag_of(&active)
                        && let Some(prev) = previous
                    {
                        st.motion.stop();
                        st.present_underlay(cx, &prev, SlotDisplayMode::ZoomUnderlay);
                    }
                    st.hidden.trim(cx, pressure);
                    st.commit_order(cx);
                });
            });
            // Keep reactive subscription to the active slot's `zoom_slot` even on first mount.
            if native_zoom {
                let _ = st.zoom_tag_of(&active);
            }
        });
    }
}

struct StackSlots<R: Routable> {
    token_palette: Option<nativeview_store::TokenPaletteId>,
    container: RegionId,
    outlet_scope: ScopeId,
    source: OutletSource<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    motion: super::slide::Motion,
    /// Visible slots: the active route and, while swiping back, its underlay.
    shown: Vec<MountedSlot<R>>,
    hidden: RetainSet<ViewId, MountedSlot<R>>,
    order: Vec<RegionChild>,
}

impl<R: Routable> StackSlots<R> {
    fn slot_of(&self, entry: &RouteEntry<R>) -> Option<&MountedSlot<R>> {
        self.shown.iter().find(|s| s.view == entry.views[0])
    }

    /// Whether the mounted slot of `entry` claimed a zoom tag, tracked.
    fn zoom_tag_of(&self, entry: &RouteEntry<R>) -> bool {
        self.slot_of(entry).is_some_and(|s| s.zoom_slot.tag().is_some())
    }

    fn reconcile(
        &mut self,
        cx: &mut MountCx<'_>,
        active: &RouteEntry<R>,
        active_mode: SlotDisplayMode,
        underlay: Option<(RouteEntry<R>, SlotDisplayMode)>,
    ) {
        let source = self.source.clone();
        source.change_entry(active, |positions| {
            // 1. Hide (or dispose) visible slots that are neither the active route nor the underlay.
            let wanted = |view: ViewId| {
                view == active.views[0] || underlay.as_ref().is_some_and(|(p, _)| p.views[0] == view)
            };
            while let Some(i) = self.shown.iter().position(|s| !wanted(s.view)) {
                let slot = self.shown.remove(i);
                if slot.ephemeral_underlay {
                    self.hidden.discard(cx, slot);
                } else {
                    let keep = if self.policy == RetentionPolicy::Unmount {
                        KeepAlive::Unmount
                    } else {
                        slot.keep_alive()
                    };
                    self.hidden.hide(cx, slot.view, slot, keep);
                }
            }
            // 2. Activate, re-show, or mount the active entry.
            self.present(cx, active, active_mode, positions);
            self.slot_of(active).map(|s| s.scroll.clone())
        });

        // 3. Reveal the previous entry underneath an edge-swipe-back or native zoom transition.
        if let Some((prev, prev_mode)) = underlay {
            self.present_underlay(cx, &prev, prev_mode);
        }

        // 4. `KeepTabs` retains only each tab's top entry (and pinned routes).
        if self.policy == RetentionPolicy::KeepTabs {
            let tab_views = (self.source.tab_views)();
            self.hidden.evict_where(cx, |view, slot| {
                tab_views.contains(view) || slot.keep_alive() == KeepAlive::Pin
            });
        }
    }

    fn present_underlay(&mut self, cx: &mut MountCx<'_>, entry: &RouteEntry<R>, mode: SlotDisplayMode) {
        let saved = self.source.scroll.as_ref().and_then(|history| history.of(entry.state_key()));
        self.present(cx, entry, mode, saved.as_deref());
    }

    fn present(
        &mut self,
        cx: &mut MountCx<'_>,
        entry: &RouteEntry<R>,
        mode: SlotDisplayMode,
        positions: Option<&[nativeview_view::ScrollPosition]>,
    ) {
        let is_underlay = !matches!(
            mode,
            SlotDisplayMode::Active
                | SlotDisplayMode::SplitDetail { .. }
                | SlotDisplayMode::SplitPrimary { .. }
        );
        let view = entry.views[0];
        if let Some(slot) = self.shown.iter_mut().find(|s| s.view == view) {
            slot.route.show(entry);
            slot.mode.set_if_changed(mode);
            slot.ephemeral_underlay &= is_underlay;
            return;
        }
        let slot = self.hidden.show(&view).inspect(|slot| slot.route.show(entry)).or_else(|| {
            // An underlay only peeks at the snapshot: a cancelled swipe discards it unsaved.
            let snapshot = if is_underlay {
                self.hidden.snapshot(&view).map(<[u8]>::to_vec)
            } else {
                self.hidden.take_snapshot(&view)
            };
            self.mount_slot(cx, entry, mode, is_underlay, snapshot, positions)
        });
        if let Some(slot) = slot {
            slot.mode.set(mode);
            self.shown.push(slot);
        }
    }

    /// Orders child regions: hidden first, swipe underlay second, active on top.
    fn commit_order(&mut self, cx: &mut MountCx<'_>) {
        self.order.clear();
        self.order
            .extend(self.hidden.iter().map(|(_, s)| RegionChild::Group(s.region)));
        let order_rank = |m: SlotDisplayMode| match m {
            SlotDisplayMode::ZoomUnderlay => 0u8,
            SlotDisplayMode::SwipeUnderlay | SlotDisplayMode::Backdrop => 1,
            SlotDisplayMode::SplitPrimary { .. } => 2,
            SlotDisplayMode::Active | SlotDisplayMode::SplitDetail { .. } => 3,
            SlotDisplayMode::Departing => 4,
            SlotDisplayMode::Suspended => 5,
        };
        for rank in 0u8..5 {
            self.order.extend(
                self.shown
                    .iter()
                    .filter(|s| s.mode.with_untracked(|m| order_rank(*m) == rank))
                    .map(|s| RegionChild::Group(s.region)),
            );
        }
        cx.regions_mut()
            .replace_group_children(self.container, &self.order);
    }

    fn mount_slot(
        &self,
        cx: &mut MountCx<'_>,
        entry: &RouteEntry<R>,
        initial_mode: SlotDisplayMode,
        ephemeral_underlay: bool,
        snapshot: Option<Vec<u8>>,
        positions: Option<&[nativeview_view::ScrollPosition]>,
    ) -> Option<MountedSlot<R>> {
        let view = entry.views[0];
        let wrapper_scope = create_keyed_child_scope(self.outlet_scope, view.get())?;
        let route_scope = create_child_scope(wrapper_scope)?;
        let region = cx
            .regions_mut()
            .create_detached_group(self.container);
        let mode = LocalSignal::new_in_scope(wrapper_scope, initial_mode);
        let zoom_slot = ZoomSlotContext::new_in_scope(wrapper_scope);
        zoom_slot.provide_in_scope(route_scope);
        let route = RouteScope::new_in_scope(wrapper_scope, entry.clone(), (self.source.ops_for)(view));
        let scroll = ScrollMemory::new();
        scroll.restore(positions.unwrap_or_default());
        let slide = self.motion.slide;

        in_scope(wrapper_scope, || {
            let last_focused = Rc::new(Cell::new(None::<NodeId>));
            let focus_track = Rc::clone(&last_focused);
            let is_dialog = move || {
                mode.get() == SlotDisplayMode::Active
                    && matches!(
                        route.entry.with(|e| e.route.presentation()),
                        RoutePresentation::Sheet | RoutePresentation::Drawer
                    )
            };
            let wrapper = Node::new()
                .style(move || slot_style(mode.get(), is_dialog(), view, slide))
                .with(ReactiveSharedTransition(move || {
                    (mode.get() == SlotDisplayMode::Active)
                        .then(|| zoom_slot.tag())
                        .flatten()
                        .map(|tag| {
                            (
                                tag,
                                HeroTransitionMode::Native,
                                SharedTransitionRole::ZoomDestination,
                            )
                        })
                }))
                .with(SlotFocusRestore {
                    scope: wrapper_scope,
                    mode,
                    is_dialog: Rc::new(is_dialog),
                    last_focused: Rc::clone(&last_focused),
                })
                .on_focus(move |ev_cx| {
                    if mode.peek() == SlotDisplayMode::Active {
                        focus_track.set(Some(ev_cx.target()));
                    }
                })
                .aria(
                    AriaProps::new()
                        .role(move || is_dialog().then_some(AriaRole::Dialog))
                        .modal(is_dialog)
                        .hidden(move || {
                            !matches!(
                                mode.get(),
                                SlotDisplayMode::Active
                                    | SlotDisplayMode::SplitPrimary { .. }
                                    | SlotDisplayMode::SplitDetail { .. }
                            )
                        }),
                )
                .child(ScopedRouteMount {
                    scope: route_scope,
                    entry: entry.clone(),
                    route,
                    scroll: self.source.scroll.is_some().then(|| scroll.clone()),
                    snapshot,
                    screens: self.screens.clone(),
                });
            let scrim = Node::new()
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let m = mode.get();
                    underlay_scrim(slide.scrim(view, m), m == SlotDisplayMode::Backdrop)
                })
                .on_press(move |_ev| {
                    if mode.peek() == SlotDisplayMode::Backdrop
                        && let Some(ops) = route.ops()
                    {
                        let _ = ops.pop();
                    }
                });
            let wrapper = wrapper.child(scrim);
            wrapper.mount(cx, &mut ChildTarget::region(region, self.token_palette));
        });

        Some(MountedSlot {
            view,
            route,
            scroll,
            wrapper_scope,
            route_scope,
            region,
            mode,
            zoom_slot,
            pause: self.policy != RetentionPolicy::Keep,
            ephemeral_underlay,
        })
    }
}

impl<R: Routable> MountedSlot<R> {
    fn keep_alive(&self) -> KeepAlive {
        self.route.entry.with_untracked(|e| e.route.keep_alive())
    }
}

struct SlotFocusRestore {
    scope: ScopeId,
    mode: LocalSignal<SlotDisplayMode>,
    is_dialog: Rc<dyn Fn() -> bool>,
    last_focused: Rc<Cell<Option<NodeId>>>,
}

fn ensure_dialog_content_pointer_auto(tx: &mut nativeview_store::Transaction<'_>, wrapper: NodeId) {
    let content_len = tx.store().children(wrapper).len().saturating_sub(1);
    for i in 0..content_len {
        let child = tx.store().children(wrapper)[i];
        if tx.store().try_row::<Interaction>(child).and_then(|r| r.pointer_events()).is_none() {
            tx.edit::<Interaction>(child).pointer_events(Some(PointerEvents::Auto));
        }
    }
}

impl Modifier for SlotFocusRestore {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let is_dialog_post = Rc::clone(&self.is_dialog);
        cx.on_node_post_mount(node, move |tx| {
            if untrack(|| (is_dialog_post)()) {
                ensure_dialog_content_pointer_auto(tx, node);
            }
        });
        let mut was_covered_by_dialog = false;
        let mut prev_dialog = false;
        create_effect_with_payload_in_scope(self.scope, move |payload| {
            let cur_mode = self.mode.get();
            let cur_dialog = (self.is_dialog)();
            if cur_mode == SlotDisplayMode::Backdrop { was_covered_by_dialog = true; }
            let entered_dialog = cur_dialog && !prev_dialog;
            let left_dialog = !cur_dialog && prev_dialog;
            let returned = cur_mode == SlotDisplayMode::Active && was_covered_by_dialog;
            if returned { was_covered_by_dialog = false; }
            prev_dialog = cur_dialog;
            let _ = with_mount_cx(payload, |cx| {
                if cur_dialog { ensure_dialog_content_pointer_auto(&mut cx.tx, node); }
                if entered_dialog {
                    let tok = cx.tx.store().try_row::<Interaction>(node).map_or(FocusRequestToken::None, |r| r.focus_request());
                    cx.tx.edit::<Interaction>(node).focusable(true).tab_index(Some(-1)).autofocus(true).focus_request(tok.next());
                } else if left_dialog && cx.tx.store().try_row::<Interaction>(node).is_some_and(|i| i.autofocus()) {
                    cx.tx.edit::<Interaction>(node).autofocus(false);
                }
                if returned {
                    let target = self.last_focused.get()
                        .filter(|&t| cx.tx.store().is_live(t) && cx.tx.store().is_connected(t))
                        .unwrap_or(node);
                    let tok = cx.tx.store().try_row::<Interaction>(target).map_or(FocusRequestToken::None, |r| r.focus_request());
                    let mut ed = cx.tx.edit::<Interaction>(target).autofocus(true).focus_request(tok.next());
                    if target == node { ed = ed.focusable(true).tab_index(Some(-1)); }
                    let _ = ed;
                }
            });
        });
    }
}

struct ScopedRouteMount<R: Routable> {
    scope: ScopeId,
    entry: RouteEntry<R>,
    route: RouteScope<R>,
    scroll: Option<ScrollMemory>,
    snapshot: Option<Vec<u8>>,
    screens: ScreenBuilder<R>,
}

impl<R: Routable> View for ScopedRouteMount<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.screens.mount(
            cx,
            target,
            self.scope,
            &self.entry,
            self.route,
            self.scroll.as_ref(),
            self.snapshot.as_deref(),
        );
    }
}
