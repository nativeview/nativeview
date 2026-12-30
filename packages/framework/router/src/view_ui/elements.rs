//! Router outlet and modal host views: [`Outlet`] and [`ModalHost`].

use std::rc::Rc;

use nativeview_reactive::{
    current_scope_id, on_cleanup, provide_context_in_scope, try_use_context, LocalSignal, Memo,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, HeroTransitionMode, SharedTransitionRole};
use nativeview_view::{AnyView, AriaProps, ChildTarget, Match, MountCx, Node, View};

#[cfg(feature = "devtools")]
use crate::devtools::{track_router_node, untrack_router_node, RouterNodeKind};
use crate::route::{Routable, RouteTransition};
use crate::stack::RouteEntry;

use super::back::{wrap_edge_swipe_container, BackGestureState};
use super::hero_transition::{ReactiveSharedTransition, ZoomSlotContext};
use super::nav::{CurrentView, RoutePart, ScreenLifecycleHandle};
use super::retention::{
    NestedOutlet, OutletSource, RetainedOutlet, RetentionPolicy, ScreenBuilder, TransitionResolver,
};
use super::{use_router, Navigator, RouteRenderer};

#[derive(Clone)]
pub(crate) struct OutletContext {
    pub(crate) render: Rc<dyn Fn() -> AnyView>,
}

#[derive(Clone)]
pub(crate) struct ModalContext {
    pub(crate) render: Rc<dyn Fn() -> AnyView>,
}

#[cfg(feature = "devtools")]
pub(super) struct TrackRouterNodeView<V> {
    pub(super) kind: RouterNodeKind,
    pub(super) target_path: Option<String>,
    pub(super) inner: V,
}

#[cfg(feature = "devtools")]
impl<V: View> View for TrackRouterNodeView<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut captured = None;
        target.capture_first_node(&mut captured, |sub| {
            self.inner.mount(cx, sub);
        });
        if let Some(node) = captured {
            track_router_node(node, self.kind, self.target_path);
            on_cleanup(move || untrack_router_node(node));
        }
    }
}

pub(crate) fn wrap_outlet_devtools<R: Routable>(route: &R, view: AnyView) -> AnyView {
    #[cfg(feature = "devtools")]
    {
        AnyView::new(TrackRouterNodeView {
            kind: RouterNodeKind::Outlet,
            target_path: Some(route.to_path()),
            inner: view,
        })
    }
    #[cfg(not(feature = "devtools"))]
    {
        let _ = route;
        view
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_outlet_context<R: Routable>(
    nav: Navigator<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    forbidden: Option<RouteRenderer<R>>,
    default_transition: RouteTransition,
    transition_for: Option<TransitionResolver<R>>,
    detail_pct: u8,
) -> OutletContext {
    let source = OutletSource {
        entry: Rc::new(move || {
            let _ = nav.rev.get();
            Some(nav.current_entry())
        }),
        previous: Rc::new(move || nav.previous_entry()),
        primary: Rc::new(move || nav.primary_entry()),
        tab_views: Rc::new(move || nav.retained_tab_views()),
        ops_for: Rc::new(move |view| nav.ops_for(Some(view))),
        scroll: Some(nav.scroll()),
        modal_open: Rc::new(move || {
            let _ = nav.rev.get();
            nav.has_modal()
        }),
        parent_focused: None,
        preload: Some(nav.preload_queue()),
        shell_lifecycle: Some(nav.shell_lifecycle()),
        default_transition,
        transition_for,
        detail_pct,
    };
    let edge_swipe: Option<Rc<dyn Fn(AnyView) -> AnyView>> = edge_swipe_enabled
        .then(|| Rc::new(move |slots| wrap_edge_swipe_container(nav, gesture, slots)) as Rc<_>);
    OutletContext {
        render: Rc::new(move || {
            let outlet = RetainedOutlet {
                source: source.clone(),
                screens: screens.clone(),
                policy,
                edge_swipe: edge_swipe.clone(),
                gesture,
            };
            match &forbidden {
                Some(render_forbidden) => {
                    wrap_forbidden_outlet(nav, AnyView::new(outlet), render_forbidden.clone())
                }
                None => AnyView::new(outlet),
            }
        }),
    }
}

fn wrap_forbidden_outlet<R: Routable>(
    nav: Navigator<R>,
    outlet: AnyView,
    render_forbidden: RouteRenderer<R>,
) -> AnyView {
    let forbidden_memo = Memo::new(move || nav.forbidden_route());
    let main_slot = Node::new()
        .style(move || {
            if nav.is_forbidden() {
                TypedStyle::new().display(nativeview_tables::tables::Display::None)
            } else {
                TypedStyle::new().width_pct(100.0).height_pct(100.0)
            }
        })
        .aria(AriaProps::new().hidden(move || nav.is_forbidden()))
        .child(outlet);
    let fallback_slot = Match::new(forbidden_memo, move |denied: &Option<R>| match denied {
        Some(route) => render_forbidden.render(route),
        None => AnyView::empty(),
    });
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
            .child((main_slot, fallback_slot)),
    )
}

pub(crate) fn make_modal_context<R: Routable>(
    nav: Navigator<R>,
    renderer: RouteRenderer<R>,
) -> ModalContext {
    ModalContext {
        render: Rc::new(move || top_modal(nav, renderer.clone())),
    }
}

/// The top modal of `nav`, shown with `renderer`.
fn top_modal<R: Routable>(nav: Navigator<R>, renderer: RouteRenderer<R>) -> AnyView {
    let top = Memo::new(move || {
        let _ = nav.rev.get();
        nav.top_modal_entry()
    });
    AnyView::new(Match::new(top, move |modal: &Option<RouteEntry<R>>| {
        let Some(modal) = modal else {
            return AnyView::empty();
        };
        let scope = current_scope_id();
        // Leaving the modal is leaving a view of its own, and the top modal is focused.
        provide_context_in_scope(
            scope,
            CurrentView(LocalSignal::new_in_scope(scope, modal.views[0])),
        );
        let modal_lifecycle = ScreenLifecycleHandle::new_in_scope(scope, true);
        nav.set_active_modal_lifecycle(Some(modal_lifecycle.clone()));
        let lifecycle_cleanup = modal_lifecycle.clone();
        on_cleanup(move || lifecycle_cleanup.dispose());
        provide_context_in_scope(scope, modal_lifecycle);
        let zoom_slot = ZoomSlotContext::new_in_scope(scope);
        zoom_slot.provide_in_scope(scope);
        let dialog = Node::new()
            .with(super::navigation::ModalBack(nav.rev))
            .aria(AriaProps::new().role(AriaRole::Dialog).modal(true))
            .with(ReactiveSharedTransition(move || {
                zoom_slot.tag().map(|tag| {
                    (
                        tag,
                        HeroTransitionMode::Native,
                        SharedTransitionRole::ZoomDestination,
                    )
                })
            }))
            .child(renderer.render(&modal.route));
        #[cfg(feature = "devtools")]
        {
            AnyView::new(TrackRouterNodeView {
                kind: RouterNodeKind::Modal,
                target_path: Some(modal.route.to_path()),
                inner: dialog,
            })
        }
        #[cfg(not(feature = "devtools"))]
        {
            AnyView::new(dialog)
        }
    }))
}

/// Renders the currently matched route from the enclosing [`super::RouterProvider`] or
/// [`super::Tabs`], disposing the previous route's scope and mounting the new route cleanly on
/// transitions.
#[derive(Debug, Clone, Copy, Default)]
pub struct Outlet;

impl Outlet {
    /// Creates a new [`Outlet`] rendering the active route of the enclosing router.
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    /// Creates the outlet of a frame: it shows the `#[nest]` part of the frame's route.
    pub fn nested<P: Routable, R: Routable, V: View + 'static>(
        part: RoutePart<P, R>,
        render: impl Fn(&R) -> V + 'static,
    ) -> NestedOutlet<P, R> {
        NestedOutlet::new(part, render)
    }

    /// Creates an [`Outlet`] with a 403 Forbidden fallback view rendered whenever a guard denies
    /// navigation with [`crate::GuardDecision::Forbidden`], preserving the underlying outlet
    /// while hidden so clearing the forbidden state restores the active screen without remounting.
    pub fn forbidden<R: Routable, V: View + 'static>(
        render_forbidden: impl Fn(&R) -> V + 'static,
    ) -> impl View {
        ForbiddenOutlet {
            render_forbidden: RouteRenderer::new(render_forbidden),
        }
    }
}

struct ForbiddenOutlet<R: Routable> {
    render_forbidden: RouteRenderer<R>,
}

impl<R: Routable> View for ForbiddenOutlet<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let nav = use_router::<R>();
        wrap_forbidden_outlet(nav, AnyView::new(Outlet::new()), self.render_forbidden)
            .mount(cx, target);
    }
}

impl View for Outlet {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let ctx = try_use_context::<OutletContext>()
            .expect("Outlet mounted outside a RouterProvider or Tabs scope");
        (ctx.render)().mount(cx, target);
    }
}

/// Renders the active modal overlay (wrapped in an accessible `AriaRole::Dialog` container with
/// `modal = true`) from the enclosing [`super::RouterProvider`] / [`super::Tabs`] or an explicit
/// renderer.
pub struct ModalHost {
    custom_render: Option<Box<dyn FnOnce() -> AnyView>>,
}

impl Default for ModalHost {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ModalHost {
    /// Renders the active modal using the `with_modal(...)` renderer registered on the enclosing
    /// [`super::RouterProvider`] or [`super::Tabs`].
    #[inline]
    pub fn new() -> Self {
        Self {
            custom_render: None,
        }
    }

    /// Renders the active modal using an explicit route renderer `render` without requiring
    /// `with_modal(...)` on the enclosing provider.
    pub fn with_renderer<R: Routable, V: View + 'static>(
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        let renderer = RouteRenderer::new(render);
        Self {
            custom_render: Some(Box::new(move || top_modal(use_router::<R>(), renderer))),
        }
    }
}

impl View for ModalHost {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if let Some(custom) = self.custom_render {
            custom().mount(cx, target);
            return;
        }
        if let Some(ctx) = try_use_context::<ModalContext>() {
            (ctx.render)().mount(cx, target);
        }
    }
}
