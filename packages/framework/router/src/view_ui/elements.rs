//! Router leaf views: [`Outlet`], [`ModalHost`], and [`Link`].

use std::rc::Rc;

#[cfg(feature = "devtools")]
use nativeview_reactive::on_cleanup;
use nativeview_reactive::{current_scope_id, try_use_context, Memo, ScopeId};
use nativeview_style::TypedStyle;
use nativeview_linking::LinkValue;
use nativeview_tables::tables::{
    AriaCurrent, AriaRole, HeroTransitionMode, Interaction, SharedTransitionRole,
};
use nativeview_view::{table_fn, AnyView, AriaProps, ChildTarget, IntoProp, Match, MountCx, Node, View};

#[cfg(feature = "devtools")]
use crate::devtools::{track_router_node, untrack_router_node, RouterNodeKind};
use crate::query::QueryParams;
use crate::route::Routable;
use crate::stack::HistoryMode;

use super::back::{wrap_edge_swipe_container, BackGestureState};
use super::hero_transition::{ReactiveSharedTransition, ZoomSlotContext};
use super::nav::{try_use_route_scope, Destination, RoutePart};
use super::retention::{
    NestedOutlet, OutletSource, RetainedOutlet, RetentionPolicy, ScreenBuilder,
};
use super::{use_active_modal, Navigator, RouteRenderer};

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
        target.with_anchor_capture(&mut captured, |sub| {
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
            AnyView::new(RetainedOutlet {
                source: source.clone(),
                screens: screens.clone(),
                policy,
                edge_swipe: edge_swipe.clone(),
                gesture,
            })
        }),
    }
}

pub(crate) fn make_modal_context<R: Routable>(
    scope: ScopeId,
    nav: Navigator<R>,
    renderer: RouteRenderer<R>,
) -> ModalContext {
    let modal_memo = Memo::new_in_scope(scope, move || {
        let _ = nav.rev.get();
        nav.active_modal()
    });
    ModalContext {
        render: Rc::new(move || {
            let r = renderer.clone();
            AnyView::new(Match::new(modal_memo, move |modal| match modal {
                Some(m) => {
                    let modal_scope = current_scope_id();
                    let zoom_slot = ZoomSlotContext::new_in_scope(modal_scope);
                    zoom_slot.provide_in_scope(modal_scope);
                    let dialog = Node::new()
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
                        .child(r.render(m));
                    #[cfg(feature = "devtools")]
                    {
                        AnyView::new(TrackRouterNodeView {
                            kind: RouterNodeKind::Modal,
                            target_path: Some(m.to_path()),
                            inner: dialog,
                        })
                    }
                    #[cfg(not(feature = "devtools"))]
                    {
                        AnyView::new(dialog)
                    }
                }
                None => AnyView::empty(),
            }))
        }),
    }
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
    /// use nativeview_router::{define_routes, Outlet};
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
    ///         Document { name: String },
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
            custom_render: Some(Box::new(move || {
                let modal_memo = use_active_modal::<R>();
                AnyView::new(Match::new(modal_memo, move |modal| match modal {
                    Some(m) => {
                        let modal_scope = current_scope_id();
                        let zoom_slot = ZoomSlotContext::new_in_scope(modal_scope);
                        zoom_slot.provide_in_scope(modal_scope);
                        AnyView::new(
                            Node::new()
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
                                .child(renderer.render(m)),
                        )
                    }
                    None => AnyView::empty(),
                }))
            })),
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
            style: None,
            test_id: None,
            accessibility_label: None,
            accessibility_hint: None,
            child: AnyView::new(child),
        }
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
    if link.shared_levels(current) < link.levels().max(current.levels()) {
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
        let href = scope.ops().href(&self.to);
        #[cfg(feature = "devtools")]
        let tracked_href = self.to.to_path();
        let to = match (self.modal, self.replace) {
            (true, _) => Destination::Modal,
            (false, true) => Destination::History(HistoryMode::Replace),
            (false, false) => Destination::History(HistoryMode::Push),
        };
        let destination = self.to.clone();
        let current = Memo::new(move || {
            scope
                .entry
                .with(|e| leads_to_current(&destination, &e.route))
                .then_some(AriaCurrent::Page)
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
                LinkValue::new(href).write(tx, node);
            }))
            .on_press(move |_ev| {
                let _ = scope.ops().navigate(route.clone(), to);
            })
            .child(self.child);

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
