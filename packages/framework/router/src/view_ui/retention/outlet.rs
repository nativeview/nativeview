//! [`RetainedOutlet`]: route outlet on the shared [`RetainSet`] core supporting every
//! [`RetentionPolicy`], `Routable::keep_alive()`, OS memory-pressure eviction, and interactive
//! edge-swipe underlays.
//!
//! Slots are keyed by view ([`RouteEntry::views`]), not by history entry: going to an entry of the
//! view that is shown already only tells the view its new route.

use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, create_keyed_child_scope,
    current_scope_id, in_scope, provide_context_in_scope, untrack, with_scope_snapshot,
    LocalSignal, ScopeId,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Display, HeroTransitionMode, SharedTransitionRole, Visibility,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    with_mount_cx, AnyView, AriaProps, ChildTarget, KeepAlive, MountCx, Node, RegionChild,
    RegionId, RetainSet, RetainSlot, ScrollMemory, SuspendedHideMode, View,
};

use crate::route::Routable;
use crate::stack::{RouteEntry, ViewId};

use super::{RetentionPolicy, ScreenBoundaries};
use crate::view_ui::back::BackGestureState;
use crate::view_ui::hero_transition::{host_supports_native_zoom, ReactiveSharedTransition, ZoomSlotContext};
use crate::view_ui::nav::{CurrentView, RouteOps, RouteScope, ScrollHistory};
use crate::view_ui::RouteRenderer;

/// Live presentation state of a mounted route slot inside [`RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
    /// Retained background route: mounted, suspended scope, `display: none`, `aria-hidden`.
    Suspended,
    /// Previous stack route revealed underneath during an interactive edge-swipe-back gesture.
    SwipeUnderlay,
    /// A page sliding off the stack after Back, no longer interactive.
    Departing,
    /// Previous stack route kept laid out underneath an active native zoom destination so the host
    /// can anchor its zoom transition and interactive swipe-to-dismiss to the source element.
    ZoomUnderlay,
}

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
        let outermost = self.source.scroll.is_some();
        let width = if outermost { gesture.measured } else { LocalSignal::new(0.0) };
        let slots_view = RetainedStackSlots {
            width,
            outlet_scope: current_scope_id(),
            source: self.source,
            screens: self.screens,
            policy: self.policy,
            gesture: self.gesture,
        };
        match self.edge_swipe {
            Some(wrap) => wrap(AnyView::new(slots_view)).mount(cx, target),
            None => Node::new()
                .style(TypedStyle::new().position_relative().overflow(nativeview_tables::tables::Overflow::Hidden).width_pct(100.0).height_pct(100.0))
                .on_layout(move |cx| {
                    let event = cx.event();
                    if outermost {
                        gesture.set_viewport_bounds(event.x(), event.width());
                    } else if event.width().is_finite() {
                        width.set_if_changed(event.width().max(0.0));
                    }
                })
                .child(slots_view)
                .mount(cx, target),
        }
    }
}

struct RetainedStackSlots<R: Routable> {
    width: LocalSignal<f32>,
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
            parent: target.parent(),
            token_palette: target.token_palette(),
            container: target.push_group(cx),
            outlet_scope,
            source: source.clone(),
            screens: self.screens,
            policy: self.policy,
            motion: super::slide::Motion::new(self.gesture, self.width),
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
            let old = st.shown.iter().find(|s| s.mode.peek() == SlotDisplayMode::Active);
            let zoom = active_has_zoom || (native_zoom && old.is_some_and(|s| s.zoom_slot.tag().is_some()));
            let motion = st.motion.update(
                old.map(|s| s.view), active.views[0], previous.as_ref().map(|p| p.views[0]), zoom,
            );
            let underlay = if let Some((view, departing)) = motion {
                let mode = if departing { SlotDisplayMode::Departing } else { SlotDisplayMode::SwipeUnderlay };
                st.shown.iter().find(|s| s.view == view).map(|s| s.route.entry.peek())
                    .or_else(|| previous.clone().filter(|p| p.views[0] == view))
                    .map(|entry| (entry, mode))
            } else if active_has_zoom {
                previous.clone().map(|p| (p, SlotDisplayMode::ZoomUnderlay))
            } else {
                None
            };
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    st.reconcile(cx, &active, underlay);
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
    parent: NodeId,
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
            self.present(cx, active, SlotDisplayMode::Active, positions);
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
        let is_underlay = mode != SlotDisplayMode::Active;
        let view = entry.views[0];
        if let Some(slot) = self.shown.iter_mut().find(|s| s.view == view) {
            slot.route.show(entry);
            slot.mode.set(mode);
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
        for wanted in [
            SlotDisplayMode::ZoomUnderlay,
            SlotDisplayMode::SwipeUnderlay,
            SlotDisplayMode::Active,
            SlotDisplayMode::Departing,
        ] {
            self.order.extend(
                self.shown
                    .iter()
                    .filter(|s| s.mode.with_untracked(|m| *m == wanted))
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
        let parent = self.parent;
        let region = cx
            .regions_mut()
            .create_detached_group(parent, self.container);
        let mode = LocalSignal::new_in_scope(wrapper_scope, initial_mode);
        let zoom_slot = ZoomSlotContext::new_in_scope(wrapper_scope);
        zoom_slot.provide_in_scope(route_scope);
        let route = RouteScope::new_in_scope(wrapper_scope, entry.clone(), (self.source.ops_for)(view));
        let scroll = ScrollMemory::new();
        scroll.restore(positions.unwrap_or_default());
        let slide = self.motion.slide;

        in_scope(wrapper_scope, || {
            let wrapper = Node::new()
                .style(move || slot_style(mode.get(), view, slide))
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
                .aria(AriaProps::new().hidden(move || mode.get() != SlotDisplayMode::Active))
                .child(ScopedRouteMount {
                    scope: route_scope,
                    entry: entry.clone(),
                    route,
                    scroll: self.source.scroll.is_some().then(|| scroll.clone()),
                    snapshot,
                    screens: self.screens.clone(),
                });
            let wrapper = wrapper.child(Node::new().style(move || underlay_scrim(slide.scrim(view))));
            wrapper.mount(cx, &mut ChildTarget::region(parent, region, self.token_palette));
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

fn slot_style(mode: SlotDisplayMode, view: ViewId, slide: super::slide::Slide) -> TypedStyle {
    let style = match mode {
        SlotDisplayMode::Suspended => return SuspendedHideMode::DisplayNone.hidden_style(),
        SlotDisplayMode::Active => TypedStyle::new()
            .position_relative()
            .width_pct(100.0)
            .height_pct(100.0),
        _ => TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .pointer_events_none(),
    };
    let style = style.display(Display::Flex).visibility(Visibility::Visible);
    let x = slide.offset(view);
    if x == 0.0 { style } else { style.transform(Transform2D::translate(x, 0.0)) }
}

fn underlay_scrim(alpha: f32) -> TypedStyle {
    if alpha <= 0.0 {
        return TypedStyle::new().display(Display::None).pointer_events_none();
    }
    let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    TypedStyle::new()
        .display(Display::Flex)
        .position_absolute()
        .inset_top_px(0.0)
        .inset_right_px(0.0)
        .inset_bottom_px(0.0)
        .inset_left_px(0.0)
        .visibility(Visibility::Visible)
        .pointer_events_none()
        .background(ColorRgba::rgba(0, 0, 0, alpha))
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
