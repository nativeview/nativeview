//! [`RetainedOutlet`]: route outlet on the shared [`RetainSet`] core supporting every
//! [`RetentionPolicy`], `Routable::keep_alive()`, OS memory-pressure eviction, and interactive
//! edge-swipe underlays.

use nativeview_abi::ColorRgba;
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope, untrack,
    with_scope_snapshot, LocalSignal, ScopeId,
};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Display, HeroTransitionMode, SharedTransitionRole, Visibility,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    with_mount_cx, AnyView, AriaProps, ChildTarget, KeepAlive, MountCx, Node, RegionChild,
    RegionId, RetainSet, RetainSlot, SuspendedHideMode, View,
};

use crate::route::Routable;
use crate::stack::RouteEntry;

use super::RetentionPolicy;
use crate::view_ui::back::BackGestureState;
use crate::view_ui::hero_transition::{host_supports_native_zoom, ReactiveSharedTransition, ZoomSlotContext};
use crate::view_ui::{Navigator, RouteRenderer};

/// Live presentation state of a mounted route slot inside [`RetainedOutlet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotDisplayMode {
    /// Active foreground route: visible, interactive, normal flow.
    Active,
    /// Retained background route: mounted, suspended scope, `display: none`, `aria-hidden`.
    Suspended,
    /// Previous stack route revealed underneath during an interactive edge-swipe-back gesture.
    SwipeUnderlay,
    /// Previous stack route kept laid out underneath an active native zoom destination so the host
    /// can anchor its zoom transition and interactive swipe-to-dismiss to the source element.
    ZoomUnderlay,
}

struct MountedSlot<R: Routable> {
    entry_id: u64,
    route: R,
    wrapper_scope: ScopeId,
    route_scope: ScopeId,
    region: RegionId,
    mode: LocalSignal<SlotDisplayMode>,
    zoom_slot: ZoomSlotContext,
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

    fn set_hidden(&self, hidden: bool) {
        self.mode.set(if hidden {
            SlotDisplayMode::Suspended
        } else {
            SlotDisplayMode::Active
        });
    }
}

/// Route content mounted directly (no wrapper) by the plain `Unmount` outlet.
struct PlainSlot {
    scope: ScopeId,
    region: RegionId,
}

impl RetainSlot for PlainSlot {
    fn scope(&self) -> ScopeId {
        self.scope
    }

    fn region(&self) -> RegionId {
        self.region
    }
}

/// Outlet view supporting every [`RetentionPolicy`] and optional interactive edge-swipe-back
/// underlay presentation without double-mounting screens.
pub(crate) struct RetainedOutlet<R: Routable> {
    pub(crate) nav: Navigator<R>,
    pub(crate) renderer: RouteRenderer<R>,
    pub(crate) policy: RetentionPolicy,
    pub(crate) edge_swipe_enabled: bool,
    pub(crate) gesture: BackGestureState,
    pub(crate) wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for RetainedOutlet<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if self.policy == RetentionPolicy::Unmount && !self.edge_swipe_enabled {
            self.mount_unmount_only(cx, target);
        } else {
            self.mount_retained_stack(cx, target);
        }
    }
}

/// Mounts `route` inside `scope`, resuming `snapshot` state when present.
fn mount_route<R: Routable>(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    scope: ScopeId,
    route: &R,
    snapshot: Option<&[u8]>,
    renderer: &RouteRenderer<R>,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
) {
    let mount = || wrap_devtools(route, renderer.render(route)).mount(cx, target);
    match snapshot {
        Some(bytes) => {
            let _ = with_scope_snapshot(scope, bytes, mount);
        }
        None => in_scope(scope, mount),
    }
}

impl<R: Routable> RetainedOutlet<R> {
    fn mount_unmount_only(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let palette = target.token_palette();
        let group = target.push_group(cx);
        let parent_scope = current_scope_id();
        let nav = self.nav;
        let renderer = self.renderer;
        let wrap_devtools = self.wrap_devtools;

        let mut past = RetainSet::<u64, PlainSlot>::new(parent_scope, RetentionPolicy::Unmount.retain_policy());
        let mut shown: Option<(u64, R, PlainSlot)> = None;

        create_effect_with_payload_in_scope(parent_scope, move |payload| {
            let _ = nav.rev.get();
            let next = nav.current_entry();
            if shown
                .as_ref()
                .is_some_and(|(id, r, _)| *id == next.entry_id && r == &next.route)
            {
                return;
            }
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if let Some((old_id, _, old)) = shown.take() {
                        past.hide(cx, old_id, old, KeepAlive::Unmount);
                    }
                    let Some(scope) = create_child_scope(parent_scope) else {
                        cx.regions_mut().replace_group_children(group, &[]);
                        return;
                    };
                    let region = cx.regions_mut().create_detached_group(parent, group);
                    let snapshot = past.take_snapshot(&next.entry_id);
                    let mut sub = ChildTarget::region(parent, region, palette);
                    mount_route(cx, &mut sub, scope, &next.route, snapshot.as_deref(), &renderer, wrap_devtools);
                    cx.regions_mut()
                        .replace_group_children(group, &[RegionChild::Group(region)]);
                    shown = Some((next.entry_id, next.route, PlainSlot { scope, region }));
                });
            });
        });
    }

    fn mount_retained_stack(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let outlet_scope = current_scope_id();
        let nav = self.nav;
        let edge_swipe_enabled = self.edge_swipe_enabled;
        let gesture = self.gesture;
        let slots_view = RetainedStackSlots {
            outlet_scope,
            nav,
            renderer: self.renderer,
            policy: self.policy,
            edge_swipe_enabled,
            gesture,
            wrap_devtools: self.wrap_devtools,
        };
        if edge_swipe_enabled {
            crate::view_ui::back::wrap_edge_swipe_container(nav, gesture, AnyView::new(slots_view))
                .mount(cx, target);
        } else {
            Node::new()
                .style(TypedStyle::new().position_relative().width_pct(100.0).height_pct(100.0))
                .child(slots_view)
                .mount(cx, target);
        }
    }
}

struct RetainedStackSlots<R: Routable> {
    outlet_scope: ScopeId,
    nav: Navigator<R>,
    renderer: RouteRenderer<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for RetainedStackSlots<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let outlet_scope = self.outlet_scope;
        let nav = self.nav;
        let edge_swipe_enabled = self.edge_swipe_enabled;
        let gesture = self.gesture;
        let mut st = StackSlots {
            parent: target.parent(),
            token_palette: target.token_palette(),
            container: target.push_group(cx),
            outlet_scope,
            renderer: self.renderer,
            policy: self.policy,
            edge_swipe_enabled,
            gesture,
            wrap_devtools: self.wrap_devtools,
            shown: Vec::with_capacity(2),
            hidden: RetainSet::new(outlet_scope, self.policy.retain_policy()),
            order: Vec::new(),
        };

        create_effect_with_payload_in_scope(outlet_scope, move |payload| {
            let _ = nav.rev.get();
            let pressure = st.hidden.track_pressure();
            let swipe_active = edge_swipe_enabled && gesture.active_signal().get();
            let active = nav.current_entry();
            let native_zoom = host_supports_native_zoom();
            // Subscribe to the active slot's claimed zoom tag (if already mounted) so pushing a
            // route with a matching Hero reveals its source route underneath as `ZoomUnderlay`.
            let active_has_zoom = native_zoom
                && st
                    .shown
                    .iter()
                    .find(|s| is_entry(s, &active))
                    .is_some_and(|s| s.zoom_slot.tag().is_some());
            let prev_entry = nav.previous_entry();
            let underlay = if swipe_active {
                prev_entry.map(|p| (p, SlotDisplayMode::SwipeUnderlay))
            } else if active_has_zoom {
                prev_entry.map(|p| (p, SlotDisplayMode::ZoomUnderlay))
            } else {
                None
            };
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    st.reconcile(cx, &nav, active.clone(), underlay);
                    // If the active slot was just mounted on this pass and its Hero immediately
                    // claimed a zoom tag, ensure the previous route is revealed on the same commit.
                    if native_zoom
                        && !swipe_active
                        && !active_has_zoom
                        && st
                            .shown
                            .iter()
                            .find(|s| is_entry(s, &active))
                            .is_some_and(|s| s.zoom_slot.tag().is_some())
                        && let Some(prev) = nav.previous_entry()
                    {
                        st.present(cx, prev, SlotDisplayMode::ZoomUnderlay);
                    }
                    st.hidden.trim(cx, pressure);
                    st.commit_order(cx);
                });
            });
            // Keep reactive subscription to the active slot's `zoom_slot` even on first mount.
            if native_zoom
                && let Some(slot) = st.shown.iter().find(|s| is_entry(s, &active))
            {
                let _ = slot.zoom_slot.tag();
            }
        });
    }
}

struct StackSlots<R: Routable> {
    parent: NodeId,
    token_palette: Option<nativeview_store::TokenPaletteId>,
    container: RegionId,
    outlet_scope: ScopeId,
    renderer: RouteRenderer<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
    /// Visible slots: the active route and, while swiping back, its underlay.
    shown: Vec<MountedSlot<R>>,
    hidden: RetainSet<u64, MountedSlot<R>>,
    order: Vec<RegionChild>,
}

fn is_entry<R: Routable>(slot: &MountedSlot<R>, entry: &RouteEntry<R>) -> bool {
    slot.entry_id == entry.entry_id && slot.route == entry.route
}

impl<R: Routable> StackSlots<R> {
    fn reconcile(
        &mut self,
        cx: &mut MountCx<'_>,
        nav: &Navigator<R>,
        active: RouteEntry<R>,
        underlay: Option<(RouteEntry<R>, SlotDisplayMode)>,
    ) {
        // 1. Hide (or dispose) visible slots that are neither the active route nor the underlay.
        let mut i = 0;
        while i < self.shown.len() {
            let slot = &self.shown[i];
            if is_entry(slot, &active) || underlay.as_ref().is_some_and(|(p, _)| is_entry(slot, p)) {
                i += 1;
                continue;
            }
            let slot = self.shown.remove(i);
            if slot.ephemeral_underlay {
                self.hidden.discard(cx, slot);
            } else {
                let keep = if self.policy == RetentionPolicy::Unmount {
                    KeepAlive::Unmount
                } else {
                    slot.route.keep_alive()
                };
                self.hidden.hide(cx, slot.entry_id, slot, keep);
            }
        }

        // 2. Activate, re-show, or mount the active entry.
        self.present(cx, active, SlotDisplayMode::Active);

        // 3. Reveal the previous entry underneath an edge-swipe-back or native zoom transition.
        if let Some((prev, prev_mode)) = underlay {
            self.present(cx, prev, prev_mode);
        }

        // 4. `KeepTabs` retains only each tab's top entry (and pinned routes).
        if self.policy == RetentionPolicy::KeepTabs {
            let tab_tops = nav.retained_tab_entry_ids();
            self.hidden.evict_where(cx, |id, slot| {
                tab_tops.contains(id) || slot.route.keep_alive() == KeepAlive::Pin
            });
        }
    }

    fn present(&mut self, cx: &mut MountCx<'_>, entry: RouteEntry<R>, mode: SlotDisplayMode) {
        let is_underlay = matches!(mode, SlotDisplayMode::SwipeUnderlay | SlotDisplayMode::ZoomUnderlay);
        if let Some(slot) = self.shown.iter_mut().find(|s| is_entry(s, &entry)) {
            slot.mode.set(mode);
            slot.ephemeral_underlay &= is_underlay;
            return;
        }
        let slot = match self.hidden.show(&entry.entry_id) {
            Some(slot) if slot.route == entry.route => Some(slot),
            Some(stale) => {
                self.hidden.discard(cx, stale);
                None
            }
            None => None,
        };
        let slot = slot.or_else(|| {
            // An underlay only peeks at the snapshot: a cancelled swipe discards it unsaved.
            let snapshot = if is_underlay {
                self.hidden.snapshot(&entry.entry_id).map(<[u8]>::to_vec)
            } else {
                self.hidden.take_snapshot(&entry.entry_id)
            };
            self.mount_slot(cx, entry.entry_id, entry.route, mode, is_underlay, snapshot.as_deref())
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
        entry_id: u64,
        route: R,
        initial_mode: SlotDisplayMode,
        ephemeral_underlay: bool,
        snapshot: Option<&[u8]>,
    ) -> Option<MountedSlot<R>> {
        let wrapper_scope = create_child_scope(self.outlet_scope)?;
        let route_scope = create_child_scope(wrapper_scope)?;
        let parent = self.parent;
        let region = cx
            .regions_mut()
            .create_detached_group(parent, self.container);
        let mode = LocalSignal::new_in_scope(wrapper_scope, initial_mode);
        let zoom_slot = ZoomSlotContext::new_in_scope(wrapper_scope);
        zoom_slot.provide_in_scope(route_scope);
        let edge_swipe_enabled = self.edge_swipe_enabled;
        let gesture = self.gesture;

        in_scope(wrapper_scope, || {
            let mut wrapper = Node::new()
                .style(move || slot_style(mode.get(), edge_swipe_enabled, gesture))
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
                    route_scope,
                    route: route.clone(),
                    snapshot: snapshot.map(<[u8]>::to_vec),
                    renderer: self.renderer.clone(),
                    wrap_devtools: self.wrap_devtools,
                });
            if edge_swipe_enabled {
                wrapper = wrapper.child(Node::new().style(move || underlay_scrim(mode.get(), gesture)));
            }
            wrapper.mount(cx, &mut ChildTarget::region(parent, region, self.token_palette));
        });

        Some(MountedSlot {
            entry_id,
            route,
            wrapper_scope,
            route_scope,
            region,
            mode,
            zoom_slot,
            ephemeral_underlay,
        })
    }
}

fn slot_style(mode: SlotDisplayMode, edge_swipe_enabled: bool, gesture: BackGestureState) -> TypedStyle {
    match mode {
        SlotDisplayMode::Active => {
            let mut s = TypedStyle::new()
                .display(Display::Flex)
                .position_relative()
                .width_pct(100.0)
                .height_pct(100.0)
                .visibility(Visibility::Visible);
            if edge_swipe_enabled {
                let tx = gesture.visual().active_translate_x;
                if tx != 0.0 {
                    s = s.transform(Transform2D::translate(tx, 0.0));
                }
            }
            s
        }
        SlotDisplayMode::Suspended => SuspendedHideMode::DisplayNone.hidden_style(),
        SlotDisplayMode::SwipeUnderlay | SlotDisplayMode::ZoomUnderlay => {
            let mut s = TypedStyle::new()
                .display(Display::Flex)
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .visibility(Visibility::Visible)
                .pointer_events_none();
            if edge_swipe_enabled && mode == SlotDisplayMode::SwipeUnderlay {
                let tx = gesture.visual().underlay_translate_x;
                s = s.transform(Transform2D::translate(tx, 0.0));
            }
            s
        }
    }
}

fn underlay_scrim(mode: SlotDisplayMode, gesture: BackGestureState) -> TypedStyle {
    if mode != SlotDisplayMode::SwipeUnderlay {
        return TypedStyle::new()
            .display(Display::None)
            .pointer_events_none();
    }
    let alpha = (gesture.visual().scrim_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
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
    route_scope: ScopeId,
    route: R,
    snapshot: Option<Vec<u8>>,
    renderer: RouteRenderer<R>,
    wrap_devtools: fn(&R, AnyView) -> AnyView,
}

impl<R: Routable> View for ScopedRouteMount<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        mount_route(
            cx,
            target,
            self.route_scope,
            &self.route,
            self.snapshot.as_deref(),
            &self.renderer,
            self.wrap_devtools,
        );
    }
}
