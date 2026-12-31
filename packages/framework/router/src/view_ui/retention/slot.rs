//! Mounted route slot container, focus-restoration modifier, and scoped mount view backing
//! [`super::RetainedOutlet`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, create_keyed_child_scope, in_scope,
    on_cleanup_in_scope, provide_context_in_scope, untrack, with_scope_snapshot, LocalSignal,
    ScopeId,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::{
    AriaRole, FocusRequestToken, HeroTransitionMode, Interaction, PointerEvents,
    SharedTransitionRole,
};
use nativeview_view::{
    with_mount_cx, AnyView, AriaProps, ChildTarget, KeepAlive, Modifier, MountCx, Node, RegionId,
    RetainSlot, ScrollMemory, View,
};

use crate::route::{Routable, RoutePresentation};
use crate::stack::{RouteEntry, ViewId};
use crate::view_ui::hero_transition::{ReactiveSharedTransition, ZoomSlotContext};
use crate::view_ui::nav::{CurrentView, RouteOps, RouteScope, ScreenLifecycleHandle};
use crate::view_ui::RouteRenderer;

use super::place::CurrentPlace;
use super::slide::Slide;
use super::style::{slot_style, underlay_scrim, SlotDisplayMode};
use super::{RetentionPolicy, ScreenBoundaries};

pub(super) struct MountedSlot<R: Routable> {
    pub(super) view: ViewId,
    pub(super) view_sig: LocalSignal<ViewId>,
    pub(super) route: RouteScope<R>,
    pub(super) scroll: ScrollMemory,
    pub(super) wrapper_scope: ScopeId,
    pub(super) route_scope: ScopeId,
    pub(super) region: RegionId,
    pub(super) mode: LocalSignal<SlotDisplayMode>,
    pub(super) zoom_slot: ZoomSlotContext,
    pub(super) lifecycle: ScreenLifecycleHandle,
    pub(super) pause: bool,
    pub(super) ephemeral_underlay: bool,
}

impl<R: Routable> MountedSlot<R> {
    #[inline]
    pub(super) fn keep_alive(&self) -> KeepAlive {
        self.route.entry.with_untracked(|e| e.route.keep_alive())
    }

    /// Updates this slot's logical `ViewId` (used when promoting an offscreen preloaded slot to
    /// its newly pushed history entry without remounting).
    pub(super) fn rebind_view(&mut self, view: ViewId) {
        self.view = view;
        self.view_sig.set_if_changed(view);
    }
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
        if hidden {
            self.lifecycle.set_focused(false);
        }
        self.mode.set(if hidden {
            SlotDisplayMode::Suspended
        } else {
            SlotDisplayMode::Active
        });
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
    pub(super) fn mount(
        &self,
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        scope: ScopeId,
        entry: &RouteEntry<R>,
        view_sig: LocalSignal<ViewId>,
        route: RouteScope<R>,
        lifecycle: ScreenLifecycleHandle,
        scroll: Option<&ScrollMemory>,
        snapshot: Option<&[u8]>,
    ) {
        provide_context_in_scope(scope, route);
        provide_context_in_scope(scope, CurrentView(view_sig));
        provide_context_in_scope(scope, lifecycle);
        if let Some(scroll) = scroll {
            provide_context_in_scope(scope, scroll.clone());
        }
        let (renderer, shown) = (self.renderer.clone(), entry.route.clone());
        let wrap = self.wrap_devtools;
        // Built inside of the scope: its signals and hooks belong to the screen.
        let mount = || {
            let screen = move || wrap(&shown, renderer.render(&shown));
            let render = self.boundaries.wrap(screen);
            crate::view_ui::navigation::observe_screen(cx, |cx| render.mount(cx, target));
        };
        match snapshot {
            Some(bytes) => {
                let _ = with_scope_snapshot(scope, bytes, mount);
            }
            None => in_scope(scope, mount),
        }
    }
}

pub(super) struct SlotFocusRestore {
    pub(super) scope: ScopeId,
    pub(super) mode: LocalSignal<SlotDisplayMode>,
    pub(super) is_dialog: Rc<dyn Fn() -> bool>,
    pub(super) last_focused: Rc<Cell<Option<NodeId>>>,
}

fn ensure_dialog_content_pointer_auto(
    tx: &mut nativeview_store::Transaction<'_>,
    wrapper: NodeId,
) {
    let content_len = tx.store().children(wrapper).len().saturating_sub(1);
    for i in 0..content_len {
        let child = tx.store().children(wrapper)[i];
        if tx
            .store()
            .try_row::<Interaction>(child)
            .and_then(|r| r.pointer_events())
            .is_none()
        {
            tx.edit::<Interaction>(child)
                .pointer_events(Some(PointerEvents::Auto));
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
            if cur_mode == SlotDisplayMode::Backdrop {
                was_covered_by_dialog = true;
            }
            let entered_dialog = cur_dialog && !prev_dialog;
            let left_dialog = !cur_dialog && prev_dialog;
            let returned =
                cur_mode.is_foreground_active() && was_covered_by_dialog;
            if returned {
                was_covered_by_dialog = false;
            }
            prev_dialog = cur_dialog;
            let _ = with_mount_cx(payload, |cx| {
                if cur_dialog {
                    ensure_dialog_content_pointer_auto(&mut cx.tx, node);
                }
                if entered_dialog {
                    let tok = cx
                        .tx
                        .store()
                        .try_row::<Interaction>(node)
                        .map_or(FocusRequestToken::None, |r| r.focus_request());
                    cx.tx
                        .edit::<Interaction>(node)
                        .focusable(true)
                        .tab_index(Some(-1))
                        .autofocus(true)
                        .focus_request(tok.next());
                } else if left_dialog
                    && cx
                        .tx
                        .store()
                        .try_row::<Interaction>(node)
                        .is_some_and(|i| i.autofocus())
                {
                    cx.tx.edit::<Interaction>(node).autofocus(false);
                }
                if returned {
                    let target = self
                        .last_focused
                        .get()
                        .filter(|&t| cx.tx.store().is_live(t) && cx.tx.store().is_connected(t))
                        .unwrap_or(node);
                    let tok = cx
                        .tx
                        .store()
                        .try_row::<Interaction>(target)
                        .map_or(FocusRequestToken::None, |r| r.focus_request());
                    let mut ed = cx
                        .tx
                        .edit::<Interaction>(target)
                        .autofocus(true)
                        .focus_request(tok.next());
                    if target == node {
                        ed = ed.focusable(true).tab_index(Some(-1));
                    }
                    let _ = ed;
                }
            });
        });
    }
}

pub(super) struct ScopedRouteMount<R: Routable> {
    pub(super) scope: ScopeId,
    pub(super) entry: RouteEntry<R>,
    pub(super) view_sig: LocalSignal<ViewId>,
    pub(super) route: RouteScope<R>,
    pub(super) lifecycle: ScreenLifecycleHandle,
    pub(super) scroll: Option<ScrollMemory>,
    pub(super) snapshot: Option<Vec<u8>>,
    pub(super) screens: ScreenBuilder<R>,
}

impl<R: Routable> View for ScopedRouteMount<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.screens.mount(
            cx,
            target,
            self.scope,
            &self.entry,
            self.view_sig,
            self.route,
            self.lifecycle,
            self.scroll.as_ref(),
            self.snapshot.as_deref(),
        );
    }
}

pub(super) struct SlotMountEnv<'a, R: Routable> {
    pub(super) token_palette: Option<nativeview_store::TokenPaletteId>,
    pub(super) container: RegionId,
    pub(super) outlet_scope: ScopeId,
    pub(super) ops_for: &'a Rc<dyn Fn(ViewId) -> Rc<dyn RouteOps<R>>>,
    pub(super) has_scroll: bool,
    pub(super) screens: &'a ScreenBuilder<R>,
    pub(super) policy: RetentionPolicy,
    pub(super) slide: Slide,
    pub(super) bar: Option<crate::TabBarController>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn mount_route_slot<R: Routable>(
    env: &SlotMountEnv<'_, R>,
    cx: &mut MountCx<'_>,
    entry: &RouteEntry<R>,
    initial_mode: SlotDisplayMode,
    ephemeral_underlay: bool,
    initial_focused: bool,
    snapshot: Option<Vec<u8>>,
    positions: Option<&[nativeview_view::ScrollPosition]>,
) -> Option<MountedSlot<R>> {
    let view = entry.views[0];
    let wrapper_scope = create_keyed_child_scope(env.outlet_scope, view.get())?;
    let route_scope = create_child_scope(wrapper_scope)?;
    let region = cx.regions_mut().create_detached_group(env.container);
    let view_sig = LocalSignal::new_in_scope(wrapper_scope, view);
    let mode = LocalSignal::new_in_scope(wrapper_scope, initial_mode);
    let zoom_slot = ZoomSlotContext::new_in_scope(wrapper_scope);
    zoom_slot.provide_in_scope(route_scope);
    CurrentPlace::provide(wrapper_scope, route_scope, mode, env.slide);
    let lifecycle = ScreenLifecycleHandle::new_in_scope(wrapper_scope, initial_focused);
    let lifecycle_for_cleanup = lifecycle.clone();
    on_cleanup_in_scope(wrapper_scope, move || {
        lifecycle_for_cleanup.dispose();
    });
    let route = RouteScope::new_in_scope(wrapper_scope, entry.clone(), (env.ops_for)(view));
    let scroll = ScrollMemory::new();
    scroll.restore(positions.unwrap_or_default());
    let slide = env.slide;
    let bar = env.bar;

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
            .style(move || {
                let mode = mode.get();
                let style = slot_style(mode, is_dialog(), view_sig.get(), slide);
                if let Some(bar) = bar
                    && matches!(
                        mode,
                        SlotDisplayMode::Active
                            | SlotDisplayMode::CardActive { .. }
                            | SlotDisplayMode::Page
                    )
                {
                    let x = bar.translation(mode == SlotDisplayMode::Page);
                    if x != 0. {
                        return style.transform(nativeview_tables::transform::Transform2D::translate(x, 0.));
                    }
                }
                style
            })
            .with(ReactiveSharedTransition(move || {
                mode.get()
                    .is_foreground_active()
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
                if mode.peek().is_foreground_active() {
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
                                | SlotDisplayMode::CardActive { .. }
                                | SlotDisplayMode::SplitPrimary { .. }
                                | SlotDisplayMode::SplitDetail { .. }
                        )
                    }),
            )
            .child(ScopedRouteMount {
                scope: route_scope,
                entry: entry.clone(),
                view_sig,
                route,
                lifecycle: lifecycle.clone(),
                scroll: env.has_scroll.then(|| scroll.clone()),
                snapshot,
                screens: env.screens.clone(),
            });
        let scrim = Node::new()
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let m = mode.get();
                underlay_scrim(slide.scrim(view_sig.get(), m), m == SlotDisplayMode::Backdrop)
            })
            .on_press(move |_ev| {
                if mode.peek() == SlotDisplayMode::Backdrop
                    && let Some(ops) = route.ops()
                {
                    let _ = ops.pop();
                }
            });
        let wrapper = wrapper.child(scrim);
        wrapper.mount(cx, &mut ChildTarget::region(region, env.token_palette));
    });

    Some(MountedSlot {
        view,
        view_sig,
        route,
        scroll,
        wrapper_scope,
        route_scope,
        region,
        mode,
        zoom_slot,
        lifecycle,
        pause: env.policy != RetentionPolicy::Keep,
        ephemeral_underlay,
    })
}
