//! Router leaf views: [`Outlet`], [`ModalHost`], and [`Link`].

use std::rc::Rc;

#[cfg(feature = "devtools")]
use nativeview_reactive::on_cleanup;
use nativeview_reactive::{current_scope_id, try_use_context, Memo, ScopeId};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, SharedTransitionMode, SharedTransitionRole};
use nativeview_view::{AnyView, AriaProps, ChildTarget, Match, MountCx, Node, View};

#[cfg(feature = "devtools")]
use crate::devtools::{track_router_node, untrack_router_node, RouterNodeKind};
use crate::route::Routable;

use super::back::BackGestureState;
use super::hero_view::{ReactiveSharedTransition, ZoomSlotContext};
use super::retention::{RetainedOutlet, RetentionPolicy};
use super::{use_active_modal, use_router, Navigator, RouteRenderer};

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

fn wrap_outlet_devtools<R: Routable>(route: &R, view: AnyView) -> AnyView {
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
    renderer: RouteRenderer<R>,
    policy: RetentionPolicy,
    edge_swipe_enabled: bool,
    gesture: BackGestureState,
) -> OutletContext {
    OutletContext {
        render: Rc::new(move || {
            AnyView::new(RetainedOutlet {
                nav,
                renderer: renderer.clone(),
                policy,
                edge_swipe_enabled,
                gesture,
                wrap_devtools: wrap_outlet_devtools::<R>,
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
                                    SharedTransitionMode::Native,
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
                                            SharedTransitionMode::Native,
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

/// Accessible navigation link rendering a pressable [`Node`] (`AriaRole::Link`) that navigates into
/// the enclosing [`Navigator<R>`] on press.
pub struct Link<R: Routable> {
    to: R,
    replace: bool,
    modal: bool,
    style: Option<TypedStyle>,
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

    /// Applies a [`TypedStyle`] to the link node.
    #[inline]
    pub fn style(mut self, style: TypedStyle) -> Self {
        self.style = Some(style);
        self
    }

    /// Attaches a test identifier (`test_id`) for headless/E2E queries.
    #[inline]
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.test_id = Some(id.into());
        self
    }

    /// Overrides the accessible label exposed to screen readers.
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

impl<R: Routable> View for Link<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let nav = use_router::<R>();
        let href = self.to.to_path();
        let label = self
            .accessibility_label
            .or_else(|| self.to.title().map(str::to_owned))
            .unwrap_or_else(|| href.clone());
        #[cfg(feature = "devtools")]
        let tracked_href = href.clone();
        let hint = self.accessibility_hint.unwrap_or(href);
        let target_route = self.to;
        let modal = self.modal;
        let replace = self.replace;

        let mut node = Node::new()
            .aria(
                AriaProps::new()
                    .role(AriaRole::Link)
                    .label(label)
                    .hint(hint),
            )
            .on_press(move |_ev| {
                if modal {
                    let _ = nav.open_modal(target_route.clone());
                } else if replace {
                    let _ = nav.replace(target_route.clone());
                } else {
                    let _ = nav.push(target_route.clone());
                }
            })
            .child(self.child);

        if let Some(tid) = self.test_id {
            node = node.test_id(tid);
        }
        if let Some(style) = self.style {
            node = node.style(style);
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
