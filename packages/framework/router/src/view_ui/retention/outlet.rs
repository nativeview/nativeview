//! [`RetainedOutlet`]: route outlet on the shared [`RetainSet`] core supporting every
//! [`RetentionPolicy`], `Routable::keep_alive()`, OS memory-pressure eviction, offscreen
//! `preload()` warming/promotion, screen focus/transition lifecycle hooks, and interactive
//! direction-aware transitions & edge-swipe underlays.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, untrack, LocalSignal, ReadSignal,
    ScopeId,
};
use nativeview_view::{
    with_mount_cx, AnyView, ChildTarget, KeepAlive, MountCx, RegionChild, RegionId,
    RetainSet, ScrollMemory, View,
};

use crate::route::{Routable, RoutePresentation, RouteTransition};
use crate::stack::{RouteEntry, ViewId};
use crate::view_ui::back::{BackGestureState, container};
use crate::view_ui::hero_transition::host_supports_native_zoom;
use crate::view_ui::nav::{
    route_preload_key, PreloadQueue, RouteOps, ScreenLifecycleHandle, ScrollHistory,
    TransitionEvent, TransitionKind,
};

use super::slide::{Motion, TransitionNotice};
use super::slot::{mount_route_slot, MountedSlot, ScreenBuilder, SlotMountEnv};
use super::style::{card_peek_label, card_peek_overlay, SlotDisplayMode};
use super::RetentionPolicy;

/// Optional per-route transition override closure configured on a navigator/outlet.
pub(crate) type TransitionResolver<R> = Rc<dyn Fn(&R) -> RouteTransition>;

/// Where an outlet gets its screens from: the history of the router, or the nested part of the
/// screen it stands in.
#[derive(Clone)]
pub(crate) struct OutletSource<R: Routable> {
    /// The entry to show, tracked. `None` keeps what is shown.
    pub(crate) entry: Rc<dyn Fn() -> Option<RouteEntry<R>>>,
    /// The entry Back leads to.
    pub(crate) previous: Rc<dyn Fn() -> Option<RouteEntry<R>>>,
    /// The entry that stays beside a [`RoutePresentation::Split`] detail.
    pub(crate) primary: Rc<dyn Fn() -> Option<RouteEntry<R>>>,
    /// Views `KeepTabs` keeps.
    pub(crate) tab_views: Rc<dyn Fn() -> Vec<ViewId>>,
    /// What the screen of a view can do.
    pub(crate) ops_for: Rc<dyn Fn(ViewId) -> Rc<dyn RouteOps<R>>>,
    /// Offsets per history entry; kept by the outermost outlet for everything inside.
    pub(crate) scroll: Option<ScrollHistory>,
    /// Whether a modal currently covers this outlet (tracks reactive updates).
    pub(crate) modal_open: Rc<dyn Fn() -> bool>,
    /// Optional parent screen focus signal (used by [`super::NestedOutlet`] so nested screens
    /// blur whenever their enclosing frame blurs).
    pub(crate) parent_focused: Option<ReadSignal<bool>>,
    /// Optional offscreen preload queue for this outlet.
    pub(crate) preload: Option<PreloadQueue<R>>,
    /// Optional router-shell lifecycle handle mirrored on transitions.
    pub(crate) shell_lifecycle: Option<ScreenLifecycleHandle>,
    /// Default transition applied when a route returns [`RouteTransition::Default`].
    pub(crate) default_transition: RouteTransition,
    /// Optional per-route transition override closure.
    pub(crate) transition_for: Option<TransitionResolver<R>>,
    /// How much of the width a detail takes, in percent.
    pub(crate) detail_pct: u8,
}

impl<R: Routable> OutletSource<R> {
    fn resolve_transition(&self, route: &R) -> RouteTransition {
        if let Some(resolver) = &self.transition_for {
            let custom = resolver(route);
            if custom != RouteTransition::Default {
                return custom;
            }
        }
        let own = route.transition();
        if own != RouteTransition::Default {
            own
        } else {
            self.default_transition
        }
    }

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
            memory.restore(positions.as_deref().unwrap_or_default());
            scroll.enter(entry.state_key(), &memory);
        }
    }
}

/// Outlet view supporting every [`RetentionPolicy`], offscreen preloading, screen lifecycle hooks,
/// direction-aware per-route transitions, and interactive edge-swipe-back underlays without
/// double-mounting screens.
pub(crate) struct RetainedOutlet<R: Routable> {
    pub(crate) source: OutletSource<R>,
    pub(crate) screens: ScreenBuilder<R>,
    pub(crate) policy: RetentionPolicy,
    pub(crate) can_pop: nativeview_reactive::CopyProp<bool>,
    pub(crate) commit: nativeview_reactive::Callback<()>,
    pub(crate) gesture: BackGestureState,
}

impl<R: Routable> View for RetainedOutlet<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let gesture = self.gesture;
        let outlet_scope = current_scope_id();
        let card_peek: LocalSignal<Option<(u16, Cow<'static, str>)>> =
            LocalSignal::new_in_scope(outlet_scope, None);
        let slots_view = RetainedStackSlots {
            outlet_scope,
            source: self.source,
            screens: self.screens,
            policy: self.policy,
            gesture,
            card_peek,
        };
        let can_pop = self.can_pop;
        let commit = self.commit;
        let pop = move || { let _ = commit.try_call(()); };
        let peek_strip = card_peek_overlay(card_peek, pop);
        container(gesture, move || can_pop.get(), pop, AnyView::new((slots_view, peek_strip)))
            .mount(cx, target);
    }
}

struct RetainedStackSlots<R: Routable> {
    outlet_scope: ScopeId,
    source: OutletSource<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    gesture: BackGestureState,
    card_peek: LocalSignal<Option<(u16, Cow<'static, str>)>>,
}

impl<R: Routable> View for RetainedStackSlots<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let outlet_scope = self.outlet_scope;
        let source = self.source;
        let card_peek = self.card_peek;
        let pager = nativeview_reactive::try_use_context::<crate::view_ui::navigation::Pager<R>>()
            .filter(|p| source.scroll.is_some() && p.owner == self.gesture.progress_signal());
        let mut st = StackSlots {
            bar: pager.as_ref().map(|p| p.bar),
            token_palette: target.token_palette(),
            container: target.push_group(cx),
            outlet_scope,
            source: source.clone(),
            screens: self.screens,
            policy: self.policy,
            motion: Motion::new(self.gesture),
            shown: Vec::with_capacity(2),
            hidden: RetainSet::new(outlet_scope, self.policy.retain_policy()),
            order: Vec::new(),
            preload_seq: u64::MAX / 2,
        };

        create_effect_with_payload_in_scope(outlet_scope, move |payload| {
            let Some(active) = (source.entry)() else { return };
            if let Some(preload) = &source.preload {
                preload.track();
            }
            let modal_open = (source.modal_open)();
            let parent_focused = source
                .parent_focused
                .is_none_or(|sig| sig.try_read().unwrap_or(false));
            let pressure = st.hidden.track_pressure();
            let native_zoom = host_supports_native_zoom();
            let active_has_zoom = native_zoom && st.zoom_tag_of(&active);
            let previous = (source.previous)().filter(|p| p.views[0] != active.views[0]);
            let old = st.shown.iter().find(|s| s.mode.peek().is_foreground_active());
            let active_pres = RoutePresentation::of(&active.route);
            st.motion.slide.gesture.set_presentation(active_pres);
            let old_pres = old.map(|s| RoutePresentation::of(&s.route.entry.peek().route));
            let old_route_transition = old.map(|s| source.resolve_transition(&s.route.entry.peek().route));
            let active_route_transition = source.resolve_transition(&active.route);
            let direction = st.motion.slide.gesture.direction.peek();
            let requested_transition = if pager.is_some()
                && st.motion.slide.gesture.action.peek() == crate::NavigationAction::SwitchTab {
                RouteTransition::None
            } else if direction == crate::stack::NavDirection::Backward {
                old_route_transition.unwrap_or(active_route_transition)
            } else {
                active_route_transition
            };
            let zoom =
                active_has_zoom || (native_zoom && old.is_some_and(|s| s.zoom_slot.tag().is_some()));
            let primary = (source.primary)().filter(|p| p.views[0] != active.views[0]);
            let split_wide = !zoom && st.motion.is_split_wide(active_pres, primary.is_some());
            let detail_pct = active.route.detail_width().and_then(super::detail_pct).unwrap_or(source.detail_pct);
            let rtl = st.motion.is_rtl();
            // What stands beside something else comes and goes without sliding over it.
            let leaves_split = old.is_some_and(|s| {
                s.view != active.views[0] && matches!(s.mode.peek(), SlotDisplayMode::SplitDetail { .. })
            });
            let (motion, notice) = st.motion.update(
                old.map(|s| s.view),
                active.views[0],
                previous.as_ref().map(|p| p.views[0]),
                active_pres,
                old_pres,
                requested_transition,
                zoom || split_wide || leaves_split,
            );
            let card_stack = match active_pres {
                RoutePresentation::CardStack { peek_px, radius_px } if !zoom && previous.is_some() => {
                    Some((peek_px, radius_px))
                }
                _ => None,
            };
            card_peek.set_if_changed(card_stack.and_then(|(px, _)| {
                previous.as_ref().map(|p| (px, card_peek_label(p.route.title())))
            }));
            let active_mode = if split_wide {
                SlotDisplayMode::SplitDetail { rtl, detail_pct }
            } else if let Some((peek_px, radius_px)) = card_stack {
                SlotDisplayMode::CardActive { peek_px, radius_px }
            } else {
                SlotDisplayMode::Active
            };
            let is_modal_pres = matches!(
                active_pres,
                RoutePresentation::Sheet | RoutePresentation::Drawer
            );
            let underlay = if split_wide {
                primary.map(|p| (p, SlotDisplayMode::SplitPrimary { rtl, detail_pct }))
            } else if let Some((view, departing)) = motion {
                let mode = if departing {
                    SlotDisplayMode::Departing
                } else if let Some((peek_px, radius_px)) = card_stack {
                    SlotDisplayMode::CardUnderlay { peek_px, radius_px }
                } else {
                    SlotDisplayMode::SwipeUnderlay
                };
                st.shown
                    .iter()
                    .find(|s| s.view == view)
                    .map(|s| s.route.entry.peek())
                    .or_else(|| previous.clone().filter(|p| p.views[0] == view))
                    .map(|entry| (entry, mode))
            } else if active_has_zoom {
                previous.clone().map(|p| (p, SlotDisplayMode::ZoomUnderlay))
            } else if let Some((peek_px, radius_px)) = card_stack {
                previous
                    .clone()
                    .map(|p| (p, SlotDisplayMode::CardUnderlay { peek_px, radius_px }))
            } else if is_modal_pres {
                previous.clone().map(|p| (p, SlotDisplayMode::Backdrop))
            } else {
                pager.as_ref().and_then(|p| p.neighbor()).map(|p| (p, SlotDisplayMode::Page))
            };
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    let exiting_lifecycle = notice.and_then(|n| st.lifecycle_for(n.exiting));
                    // Emit exiting start (and immediate end) BEFORE `reconcile` disposes
                    // `RetentionPolicy::Unmount` slots so exiting hooks always fire.
                    if let Some(n) = notice
                        && let Some(ex) = &exiting_lifecycle
                    {
                        let exit_ev = TransitionEvent {
                            kind: TransitionKind::Exit,
                            direction: n.direction,
                            interrupted: false,
                        };
                        ex.emit_transition_start(exit_ev);
                        if n.immediate {
                            ex.emit_transition_end(exit_ev);
                        }
                    }
                    st.reconcile(cx, &active, active_mode, underlay, !modal_open && parent_focused);
                    if native_zoom
                        && !active_has_zoom
                        && st.zoom_tag_of(&active)
                        && let Some(prev) = previous
                    {
                        st.motion.stop();
                        st.present_underlay(cx, &prev, SlotDisplayMode::ZoomUnderlay);
                    }
                    st.process_preloads(cx, &active);
                    st.hidden.trim(cx, pressure);
                    if let Some(preload) = &st.source.preload {
                        preload.retain_warm(|view| st.hidden.contains(view));
                    }
                    st.commit_order(cx);
                    if let Some(n) = notice {
                        let entering_lifecycle = st.lifecycle_for(n.entering);
                        st.dispatch_transition_notice(n, entering_lifecycle, exiting_lifecycle);
                    }
                });
            });
            if native_zoom {
                let _ = st.zoom_tag_of(&active);
            }
        });
    }
}

struct StackSlots<R: Routable> {
    bar: Option<crate::TabBarController>,
    token_palette: Option<nativeview_store::TokenPaletteId>,
    container: RegionId,
    outlet_scope: ScopeId,
    source: OutletSource<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    motion: Motion,
    shown: Vec<MountedSlot<R>>,
    hidden: RetainSet<ViewId, MountedSlot<R>>,
    order: Vec<RegionChild>,
    preload_seq: u64,
}

impl<R: Routable> StackSlots<R> {
    fn slot_of(&self, entry: &RouteEntry<R>) -> Option<&MountedSlot<R>> {
        self.shown.iter().find(|s| s.view == entry.views[0])
    }

    fn zoom_tag_of(&self, entry: &RouteEntry<R>) -> bool {
        self.slot_of(entry).is_some_and(|s| s.zoom_slot.tag().is_some())
    }

    fn lifecycle_for(&self, view: ViewId) -> Option<ScreenLifecycleHandle> {
        self.shown
            .iter()
            .find(|s| s.view == view)
            .map(|s| s.lifecycle.clone())
            .or_else(|| {
                self.hidden
                    .iter()
                    .find(|(v, _)| **v == view)
                    .map(|(_, s)| s.lifecycle.clone())
            })
    }

    fn dispatch_transition_notice(
        &mut self,
        notice: TransitionNotice,
        entering: Option<ScreenLifecycleHandle>,
        exiting: Option<ScreenLifecycleHandle>,
    ) {
        let enter_start = TransitionEvent {
            kind: TransitionKind::Enter,
            direction: notice.direction,
            interrupted: false,
        };
        let shell = self.source.shell_lifecycle.clone();
        if let Some(en) = &entering {
            en.emit_transition_start(enter_start);
        }
        if let Some(sh) = &shell {
            sh.emit_transition_start(enter_start);
        }
        if notice.immediate {
            if let Some(en) = &entering {
                en.emit_transition_end(enter_start);
            }
            if let Some(sh) = &shell {
                sh.emit_transition_end(enter_start);
            }
        } else {
            let dir = notice.direction;
            self.motion.set_on_settle(move |interrupted| {
                let exit_end = TransitionEvent {
                    kind: TransitionKind::Exit,
                    direction: dir,
                    interrupted,
                };
                let enter_end = TransitionEvent {
                    kind: TransitionKind::Enter,
                    direction: dir,
                    interrupted,
                };
                if let Some(ex) = &exiting {
                    ex.emit_transition_end(exit_end);
                }
                if let Some(en) = &entering {
                    en.emit_transition_end(enter_end);
                }
                if let Some(sh) = &shell {
                    sh.emit_transition_end(enter_end);
                }
            });
        }
    }

    fn reconcile(
        &mut self,
        cx: &mut MountCx<'_>,
        active: &RouteEntry<R>,
        active_mode: SlotDisplayMode,
        underlay: Option<(RouteEntry<R>, SlotDisplayMode)>,
        foreground_focused: bool,
    ) {
        let source = self.source.clone();
        source.change_entry(active, |positions| {
            let wanted = |view: ViewId| {
                view == active.views[0]
                    || underlay.as_ref().is_some_and(|(p, _)| p.views[0] == view)
            };
            while let Some(i) = self.shown.iter().position(|s| !wanted(s.view)) {
                let slot = self.shown.remove(i);
                slot.lifecycle.set_focused(false);
                if slot.ephemeral_underlay {
                    slot.lifecycle.dispose();
                    self.hidden.discard(cx, slot);
                } else {
                    let keep = if self.policy == RetentionPolicy::Unmount {
                        KeepAlive::Unmount
                    } else {
                        slot.keep_alive()
                    };
                    if keep == KeepAlive::Unmount {
                        slot.lifecycle.dispose();
                    }
                    self.hidden.hide(cx, slot.view, slot, keep);
                }
            }
            self.present(cx, active, active_mode, positions, foreground_focused);
            self.slot_of(active).map(|s| s.scroll.clone())
        });

        if let Some((prev, prev_mode)) = underlay {
            let prev_focused = foreground_focused
                && matches!(prev_mode, SlotDisplayMode::SplitPrimary { .. });
            self.present_underlay_with_focus(cx, &prev, prev_mode, prev_focused);
        }

        // Synchronize focus across every shown slot so modal open/dismiss & split modes stay exact.
        for slot in &self.shown {
            let mode = slot.mode.peek();
            let slot_focused = foreground_focused
                && matches!(
                    mode,
                    SlotDisplayMode::Active
                        | SlotDisplayMode::CardActive { .. }
                        | SlotDisplayMode::SplitDetail { .. }
                        | SlotDisplayMode::SplitPrimary { .. }
                );
            slot.lifecycle.set_focused(slot_focused);
        }

        if self.policy == RetentionPolicy::KeepTabs {
            let tab_views = (self.source.tab_views)();
            let preload = self.source.preload.as_ref();
            self.hidden.evict_where(cx, |view, slot| {
                tab_views.contains(view)
                    || slot.keep_alive() == KeepAlive::Pin
                    || preload.is_some_and(|p| p.contains_warm(view))
            });
        }
    }

    fn process_preloads(&mut self, cx: &mut MountCx<'_>, active: &RouteEntry<R>) {
        let Some(preload) = self.source.preload.clone() else {
            return;
        };
        let requests = preload.drain_pending();
        if requests.is_empty() || self.policy.retain_policy().max_hidden == 0 {
            return;
        }
        let active_key = route_preload_key(&active.route, active.instance_id.as_deref());
        for req in requests {
            if req.key == active_key {
                continue;
            }
            let already_mounted = self.shown.iter().any(|s| {
                s.route
                    .entry
                    .with_untracked(|e| route_preload_key(&e.route, e.instance_id.as_deref()) == req.key)
            }) || self.hidden.iter().any(|(_, s)| {
                s.route
                    .entry
                    .with_untracked(|e| route_preload_key(&e.route, e.instance_id.as_deref()) == req.key)
            });
            if already_mounted {
                continue;
            }
            self.preload_seq = self.preload_seq.wrapping_add(1).max(u64::MAX / 2);
            let entry = RouteEntry::following_with_id(
                self.preload_seq,
                req.route,
                req.instance_id,
                None,
            );
            let view = entry.views[0];
            if let Some(slot) = self.mount_slot(
                cx,
                &entry,
                SlotDisplayMode::Suspended,
                false,
                false,
                None,
                None,
            ) {
                self.hidden.hide(cx, view, slot, KeepAlive::Inherit);
                preload.record_warm(req.key, view);
            }
        }
    }

    fn present_underlay(&mut self, cx: &mut MountCx<'_>, entry: &RouteEntry<R>, mode: SlotDisplayMode) {
        self.present_underlay_with_focus(cx, entry, mode, false);
    }

    fn present_underlay_with_focus(
        &mut self,
        cx: &mut MountCx<'_>,
        entry: &RouteEntry<R>,
        mode: SlotDisplayMode,
        initial_focused: bool,
    ) {
        let saved = self
            .source
            .scroll
            .as_ref()
            .and_then(|history| history.of(entry.state_key()));
        self.present(cx, entry, mode, saved.as_deref(), initial_focused);
    }

    fn present(
        &mut self,
        cx: &mut MountCx<'_>,
        entry: &RouteEntry<R>,
        mode: SlotDisplayMode,
        positions: Option<&[nativeview_view::ScrollPosition]>,
        initial_focused: bool,
    ) {
        let is_underlay = !matches!(
            mode,
            SlotDisplayMode::Active
                | SlotDisplayMode::CardActive { .. }
                | SlotDisplayMode::SplitDetail { .. }
                | SlotDisplayMode::SplitPrimary { .. }
        );
        let view = entry.views[0];
        if let Some(slot) = self.shown.iter_mut().find(|s| s.view == view) {
            slot.route.show(entry);
            slot.mode.set_if_changed(mode);
            slot.ephemeral_underlay &= is_underlay && !mode.is_card_underlay();
            return;
        }
        let mut slot = self.hidden.show(&view).inspect(|slot| slot.route.show(entry));
        // Promote an offscreen preloaded slot instantaneously with zero remounts!
        if slot.is_none()
            && !is_underlay
            && let Some(preload) = &self.source.preload
        {
            let key = route_preload_key(&entry.route, entry.instance_id.as_deref());
            if let Some(warm_view) = preload.take_warm(key)
                && let Some(mut promoted) = self.hidden.show(&warm_view)
            {
                promoted.rebind_view(view);
                promoted.route.show(entry);
                promoted.route.ops.set((self.source.ops_for)(view));
                slot = Some(promoted);
            }
        }
        let slot = slot.or_else(|| {
            let snapshot = if is_underlay {
                self.hidden.snapshot(&view).map(<[u8]>::to_vec)
            } else {
                self.hidden.take_snapshot(&view)
            };
            let ephemeral = is_underlay
                && mode != SlotDisplayMode::Page
                && !mode.is_card_underlay();
            self.mount_slot(cx, entry, mode, ephemeral, initial_focused, snapshot, positions)
        });
        if let Some(slot) = slot {
            slot.mode.set(mode);
            self.shown.push(slot);
        }
    }

    fn commit_order(&mut self, cx: &mut MountCx<'_>) {
        self.order.clear();
        self.order
            .extend(self.hidden.iter().map(|(_, s)| RegionChild::Group(s.region)));
        let order_rank = |m: SlotDisplayMode| match m {
            SlotDisplayMode::ZoomUnderlay => 0u8,
            SlotDisplayMode::Page
            | SlotDisplayMode::SwipeUnderlay
            | SlotDisplayMode::Backdrop
            | SlotDisplayMode::CardUnderlay { .. } => 1,
            SlotDisplayMode::SplitPrimary { .. } => 2,
            SlotDisplayMode::Active
            | SlotDisplayMode::CardActive { .. }
            | SlotDisplayMode::SplitDetail { .. } => 3,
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

    #[allow(clippy::too_many_arguments)]
    fn mount_slot(
        &self,
        cx: &mut MountCx<'_>,
        entry: &RouteEntry<R>,
        initial_mode: SlotDisplayMode,
        ephemeral_underlay: bool,
        initial_focused: bool,
        snapshot: Option<Vec<u8>>,
        positions: Option<&[nativeview_view::ScrollPosition]>,
    ) -> Option<MountedSlot<R>> {
        let env = SlotMountEnv {
            token_palette: self.token_palette,
            container: self.container,
            outlet_scope: self.outlet_scope,
            ops_for: &self.source.ops_for,
            has_scroll: self.source.scroll.is_some(),
            screens: &self.screens,
            policy: self.policy,
            slide: self.motion.slide,
            bar: self.bar,
        };
        mount_route_slot(
            &env,
            cx,
            entry,
            initial_mode,
            ephemeral_underlay,
            initial_focused,
            snapshot,
            positions,
        )
    }
}
