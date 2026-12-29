//! Router leaf views: [`Outlet`], [`ModalHost`], and [`Link`].

use std::rc::Rc;

#[cfg(feature = "devtools")]
use nativeview_reactive::on_cleanup;
use nativeview_reactive::{current_scope_id, provide_context_in_scope, try_use_context, Memo};
use nativeview_style::TypedStyle;
use nativeview_linking::LinkValue;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, HeroTransitionMode, Interaction, SharedTransitionRole,
};
use nativeview_view::{table_effect, table_fn, AnyView, AriaProps, ChildTarget, IntoProp, Match, MountCx, Node, View};

#[cfg(feature = "devtools")]
use crate::devtools::{track_router_node, untrack_router_node, RouterNodeKind};
use crate::query::QueryParams;
use crate::route::{PrefetchStrategy, Routable};
use crate::stack::{HistoryMode, RouteEntry};

use super::back::{wrap_edge_swipe_container, BackGestureState};
use super::hero_transition::{ReactiveSharedTransition, ZoomSlotContext};
use super::nav::{try_use_route_scope, CurrentView, Destination, RoutePart};
use super::prefetch::RouterPrefetch;
use super::retention::{
    NestedOutlet, OutletSource, RetainedOutlet, RetentionPolicy, ScreenBuilder,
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
struct TrackRouterNodeView<V> {
    kind: RouterNodeKind,
    target_path: Option<String>,
    inner: V,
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

pub(crate) fn make_outlet_context<R: Routable>(
    nav: Navigator<R>,
    screens: ScreenBuilder<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
    forbidden: Option<RouteRenderer<R>>,
) -> OutletContext {
    let source = OutletSource {
        entry: Rc::new(move || {
            let _ = nav.rev.get();
            Some(nav.current_entry())
        }),
        previous: Rc::new(move || nav.previous_entry()),
        tab_views: Rc::new(move || nav.retained_tab_views()),
        ops_for: Rc::new(move |view| nav.ops_for(Some(view))),
        scroll: Some(nav.scroll()),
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

pub(crate) fn make_modal_context<R: Routable>(nav: Navigator<R>, renderer: RouteRenderer<R>) -> ModalContext {
    ModalContext { render: Rc::new(move || top_modal(nav, renderer.clone())) }
}

/// The top modal of `nav`, shown with `renderer`.
fn top_modal<R: Routable>(nav: Navigator<R>, renderer: RouteRenderer<R>) -> AnyView {
    let top = Memo::new(move || {
        let _ = nav.rev.get();
        nav.top_modal_entry()
    });
    AnyView::new(Match::new(top, move |modal: &Option<RouteEntry<R>>| {
        let Some(modal) = modal else { return AnyView::empty() };
        let scope = current_scope_id();
        // Leaving the modal is leaving a view of its own.
        provide_context_in_scope(scope, CurrentView(modal.views[0]));
        let zoom_slot = ZoomSlotContext::new_in_scope(scope);
        zoom_slot.provide_in_scope(scope);
        let dialog = Node::new()
            .aria(AriaProps::new().role(AriaRole::Dialog).modal(true))
            .with(ReactiveSharedTransition(move || {
                zoom_slot.tag().map(|tag| (tag, HeroTransitionMode::Native, SharedTransitionRole::ZoomDestination))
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
    ///
    /// The frame is built again when one of its own path fields changes, the page inside when the
    /// path of the nested route does.
    ///
    /// ```rust
    /// use nativeview_router::{define_routes, Outlet, Segment};
    /// use nativeview_view::{Node, Text, View};
    ///
    /// define_routes! {
    ///     pub enum AppRoute {
    ///         #[route("/projects/:id/*page")]
    ///         Project { id: u64, #[nest] page: ProjectPage },
    ///     }
    /// }
    /// define_routes! {
    ///     pub enum ProjectPage {
    ///         #[route("/")]
    ///         Overview,
    ///         #[route("/documents/:name")]
    ///         Document { name: Segment },
    ///     }
    /// }
    ///
    /// fn project_frame(id: u64) -> impl View {
    ///     Node::new().child(Text(format!("Project {id}"))).child(Outlet::nested(
    ///         |route: &mut AppRoute| match route {
    ///             AppRoute::Project { page, .. } => Some(page),
    ///         },
    ///         |page: &ProjectPage| Text(format!("{page:?}")),
    ///     ))
    /// }
    /// ```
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

/// Navigation link to a route.
///
/// On the web it is an `<a href>` (with `nativeview-linking-web` installed on the backend): it can
/// be opened in a new tab with a middle or Cmd/Ctrl click, copied from the context menu, and is
/// found by crawlers. A plain click stays in the app. Assistive technology hears that it is a link,
/// and whether it leads to the current page.
pub struct Link<R: Routable> {
    to: R,
    replace: bool,
    modal: bool,
    exact: bool,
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
            prefetch_strategy: None,
            intent: None,
            style: None,
            test_id: None,
            accessibility_label: None,
            accessibility_hint: None,
            child: AnyView::new(child),
        }
    }

    /// Overrides the [`PrefetchStrategy`] (`None`, `Intent`, `Hover`, `PointerDown`, or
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
        let task = std::cell::Cell::new(None::<nativeview_reactive::Task>);
        self.intent = Some(Box::new(move |owner, route| {
            if !task.get().is_some_and(|t| t.is_alive()) {
                let load = load.clone();
                task.set(nativeview_reactive::spawn_in_scope(owner, async move { load(route).await }));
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
    let (Ok((_, link)), Ok((_, current))) = (QueryParams::from_uri(&link), QueryParams::from_uri(&current))
    else {
        return false;
    };
    link.iter().all(|pair| current.iter().any(|other| other == pair))
}

impl<R: Routable> View for Link<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let scope = try_use_route_scope::<R>()
            .expect("Link mounted outside a router of its route type");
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
                .with(|e| if exact { destination == e.route } else { leads_to_current(&destination, &e.route) })
                .then_some(AriaCurrent::Page)
        });
        let chunk = self.to.split_chunk_id();
        let strategy = self.prefetch_strategy.unwrap_or_else(|| self.to.prefetch_strategy());
        let router_prefetch = try_use_context::<RouterPrefetch<R>>();
        let has_router_prefetch = router_prefetch.as_ref().is_some_and(RouterPrefetch::has_handler);
        let intent = (strategy != PrefetchStrategy::None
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
                })
            });
        let route = self.to;

        let mut aria = AriaProps::new().role(AriaRole::Link).current(current);
        if let Some(label) = self.accessibility_label {
            aria = aria.label(label);
        }
        if let Some(hint) = self.accessibility_hint {
            aria = aria.hint(hint);
        }
        let mut node = Node::new()
            .aria(aria)
            .with(table_fn(move |tx, node| {
                tx.edit::<Interaction>(node).focusable(true);
            }))
            .with(table_effect(href, |tx, node, href: &String| LinkValue::new(href.as_str()).write(tx, node)))
            .on_press(move |_ev| {
                if let Some(ops) = scope.ops() {
                    let _ = ops.navigate(route.clone(), to);
                }
            })
            .child(self.child);

        if let Some(intent) = intent {
            match strategy {
                PrefetchStrategy::None => {}
                PrefetchStrategy::Intent => {
                    let enter = intent.clone();
                    let focus = intent.clone();
                    node = node
                        .on_focus(move |_| focus())
                        .on_pointer(nativeview_abi::InteractionEvent::PointerEnter, move |_| enter())
                        .on_pointer(nativeview_abi::InteractionEvent::PointerDown, move |_| intent());
                }
                PrefetchStrategy::Hover => {
                    let focus = intent.clone();
                    node = node
                        .on_focus(move |_| focus())
                        .on_pointer(nativeview_abi::InteractionEvent::PointerEnter, move |_| intent());
                }
                PrefetchStrategy::PointerDown => {
                    node = node.on_pointer(
                        nativeview_abi::InteractionEvent::PointerDown,
                        move |_| intent(),
                    );
                }
                PrefetchStrategy::Viewport => {
                    let fired = std::cell::Cell::new(false);
                    let gesture = super::back::try_use_back_gesture_state();
                    node = node.on_layout(move |ev_cx| {
                        let ev = ev_cx.event();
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
                        intent();
                    });
                }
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
            TrackRouterNodeView {
                kind: RouterNodeKind::Link,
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
