//! [`NestedOutlet`]: the outlet of a frame for its nested route.

use std::any::Any;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect_in_scope, current_scope_id, in_scope,
    provide_context_in_scope,
};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

use crate::gesture::EdgeSwipeConfig;
use crate::route::{Routable, RouteTransition};
use crate::stack::{HistoryMode, NavigationError, RouteEntry, ViewId};
use crate::view_ui::back::{
    use_back_gesture_state, wrap_edge_swipe_container_with, BackGestureState,
};
use crate::view_ui::elements::wrap_outlet_devtools;
use crate::view_ui::nav::{
    primary_of, try_use_is_focused, try_use_route_scope, Destination, RouteOps, RoutePart, RouteScope,
};
use crate::view_ui::RouteRenderer;

use super::outlet::{OutletSource, RetainedOutlet, TransitionResolver};
use super::slot::ScreenBuilder;
use super::{screen_builders, RetentionPolicy, ScreenBoundaries};

/// Shows the nested route of a screen inside its frame. Created by
/// [`Outlet::nested`](crate::Outlet::nested).
///
/// The frame stays mounted while the nested route changes. Below, [`crate::use_route`],
/// [`crate::use_url_state`] and [`crate::Link`] work with the nested route type, so a set of pages
/// can be used in any app that has a place for it.
pub struct NestedOutlet<P: Routable, R: Routable> {
    part: RoutePart<P, R>,
    renderer: RouteRenderer<R>,
    retention: RetentionPolicy,
    boundaries: ScreenBoundaries,
    edge_swipe: Option<EdgeSwipeConfig>,
    default_transition: RouteTransition,
    transition_for: Option<TransitionResolver<R>>,
    detail_pct: u8,
}

impl<P: Routable, R: Routable> NestedOutlet<P, R> {
    pub(crate) fn new<V: View + 'static>(
        part: RoutePart<P, R>,
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        Self {
            part,
            renderer: RouteRenderer::new(render),
            retention: RetentionPolicy::default_for_router(),
            boundaries: ScreenBoundaries::default(),
            edge_swipe: None,
            default_transition: RouteTransition::Default,
            transition_for: None,
            detail_pct: super::DEFAULT_DETAIL_PCT,
        }
    }

    /// Overrides the default [`RouteTransition`] for nested routes returning
    /// [`RouteTransition::Default`].
    #[inline]
    pub fn default_transition(mut self, transition: RouteTransition) -> Self {
        self.default_transition = transition;
        self
    }

    /// Configures a per-route [`RouteTransition`] selector for nested screens.
    pub fn transition_for(mut self, f: impl Fn(&R) -> RouteTransition + 'static) -> Self {
        self.transition_for = Some(Rc::new(f));
        self
    }

    /// Configures how inactive pages are retained, like
    /// [`RouterProvider::retention`](crate::RouterProvider::retention).
    #[inline]
    pub fn retention(mut self, policy: RetentionPolicy) -> Self {
        self.retention = policy;
        self
    }

    /// Enables interactive leading-edge swipe-back gestures inside this nested outlet with
    /// `config` (otherwise inherits from the enclosing router's edge-swipe setting).
    #[inline]
    pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
        self.edge_swipe = Some(config);
        self
    }

    screen_builders!();
}

impl<P: Routable, R: Routable> View for NestedOutlet<P, R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = try_use_route_scope::<P>()
            .expect("nested Outlet mounted outside a screen of its parent route");
        let outer_gesture = use_back_gesture_state();
        let part = self.part;
        let enabled = self.edge_swipe.is_some() || outer_gesture.edge_swipe_enabled;
        let initial_cfg = self.edge_swipe.unwrap_or_else(|| outer_gesture.config.peek());

        let Some(nested_scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let parent_focused = try_use_is_focused();
        let nested_gesture = BackGestureState::new_in_scope(
            nested_scope,
            initial_cfg,
            outer_gesture.action,
            outer_gesture.direction,
            enabled,
        )
        .with_parent_external(nested_scope, outer_gesture);
        let explicit_cfg = self.edge_swipe;
        create_effect_in_scope(nested_scope, move || match explicit_cfg {
            Some(cfg) => {
                let reduced = cfg.reduced_motion
                    || nativeview_interop::traits::use_trait::<
                        nativeview_interop::traits::ReducedMotion,
                    >();
                let rtl = cfg.rtl
                    || nativeview_interop::traits::use_trait::<nativeview_interop::traits::Locale>()
                        .is_rtl();
                nested_gesture.set_config(cfg.rtl(rtl).reduced_motion(reduced));
            }
            None => nested_gesture.set_config(outer_gesture.config.get()),
        });
        // Mirror external OS predictive-back progress (e.g. Android 14+ OnBackAnimationCallback)
        // delivered to the outer router's BackGestureState into this nested outlet when it owns
        // the previous sibling page.
        create_effect_in_scope(nested_scope, move || {
            let outer_active = outer_gesture.active_signal().get();
            let outer_progress = outer_gesture.progress_signal().get();
            if outer_active && outer_gesture.is_external() && !nested_gesture.is_pointer_dragging()
            {
                let can_pop = nativeview_reactive::untrack(|| {
                    parent
                        .ops()
                        .is_some_and(|ops| !ops.has_modal() && ops.can_pop_sync())
                        && below(parent, part, 1).is_some()
                });
                nested_gesture.apply_external_progress(outer_progress, can_pop);
            } else if !outer_active && nested_gesture.is_external() {
                nested_gesture.cancel();
            }
        });
        provide_context_in_scope(nested_scope, nested_gesture);

        let edge_swipe: Option<Rc<dyn Fn(AnyView) -> AnyView>> = enabled.then(|| {
            Rc::new(move |slots| {
                wrap_edge_swipe_container_with(
                    move || {
                        let Some(ops) = parent.ops() else { return false };
                        if ops.has_modal() || !ops.can_pop_sync() {
                            return false;
                        }
                        below(parent, part, 1).is_some()
                    },
                    move || {
                        if let Some(ops) = parent.ops() {
                            let _ = ops.pop();
                        }
                    },
                    Some(outer_gesture),
                    nested_gesture,
                    slots,
                )
            }) as Rc<_>
        });

        let default_transition = self.default_transition;
        let transition_for = self.transition_for;
        let detail_pct = self.detail_pct;
        in_scope(nested_scope, || {
            RetainedOutlet {
                source: OutletSource {
                    entry: Rc::new(move || project(parent.entry.get(), part)),
                    previous: Rc::new(move || below(parent, part, 1)),
                    primary: Rc::new(move || primary_of(|steps| below(parent, part, steps))),
                    tab_views: Rc::new(Vec::new),
                    ops_for: Rc::new(move |view| Rc::new(NestedOps { parent, part, view })),
                    scroll: None,
                    modal_open: Rc::new(move || parent.ops().is_some_and(|ops| ops.has_modal())),
                    parent_focused,
                    preload: None,
                    shell_lifecycle: None,
                    default_transition,
                    transition_for,
                    detail_pct,
                },
                screens: ScreenBuilder {
                    renderer: self.renderer,
                    boundaries: self.boundaries,
                    wrap_devtools: wrap_outlet_devtools::<R>,
                },
                policy: self.retention,
                edge_swipe,
                gesture: nested_gesture,
            }
            .mount(cx, target);
        });
    }
}

fn project<P: Routable, R: Routable>(mut entry: RouteEntry<P>, part: RoutePart<P, R>) -> Option<RouteEntry<R>> {
    let route = part(&mut entry.route)?.clone();
    let instance_id = route.route_instance_id().map(std::borrow::Cow::into_owned);
    Some(RouteEntry { entry_id: entry.entry_id, route, instance_id, views: entry.views.nested()? })
}

/// The entry so many steps back, if it is in the same frame.
fn below<P: Routable, R: Routable>(parent: RouteScope<P>, part: RoutePart<P, R>, steps: isize) -> Option<RouteEntry<R>> {
    let before = parent.ops()?.below(steps)?;
    (before.views[0] == parent.entry.with(|e| e.views[0])).then(|| project(before, part)).flatten()
}

/// Operations of a nested screen: those of its parent, on its part of the parent's route.
struct NestedOps<P: Routable, R: Routable> {
    parent: RouteScope<P>,
    part: RoutePart<P, R>,
    view: ViewId,
}

impl<P: Routable, R: Routable> NestedOps<P, R> {
    /// `route` in the frame as `frame` is.
    fn whole(&self, mut frame: P, route: &R) -> Option<P> {
        *(self.part)(&mut frame)? = route.clone();
        Some(frame)
    }
}

impl<P: Routable, R: Routable> RouteOps<R> for NestedOps<P, R> {
    fn below(&self, steps: isize) -> Option<RouteEntry<R>> {
        below(self.parent, self.part, steps)
    }

    fn pop(&self) -> Result<(), NavigationError> {
        self.parent.ops().ok_or(NavigationError::NotShown)?.pop()
    }

    fn can_pop_sync(&self) -> bool {
        self.parent.ops().is_some_and(|ops| ops.can_pop_sync())
    }

    fn has_modal(&self) -> bool {
        self.parent.ops().is_some_and(|ops| ops.has_modal())
    }

    fn href(&self, route: &R) -> String {
        self.whole(self.parent.entry.with(|e| e.route.clone()), route)
            .and_then(|whole| Some(self.parent.ops()?.href(&whole)))
            .unwrap_or_else(|| route.to_path())
    }

    fn navigate(&self, route: R, to: Destination) -> Result<(), NavigationError> {
        let frame = self.parent.entry.with_untracked(|e| e.route.clone());
        let whole = self.whole(frame, &route).ok_or(NavigationError::NotShown)?;
        self.parent.ops().ok_or(NavigationError::NotShown)?.navigate(whole, to)
    }

    fn edit(&self, mode: HistoryMode, f: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        if self.parent.entry.with_untracked(|e| e.views.get(1) != Some(&self.view)) {
            return Err(NavigationError::NotShown);
        }
        self.parent.ops().ok_or(NavigationError::NotShown)?.edit(mode, &mut |whole| {
            if let Some(route) = (self.part)(whole) {
                f(route);
            }
        })
    }

    fn part_of(&self, outermost: &dyn Any) -> Option<R> {
        (self.part)(&mut self.parent.ops()?.part_of(outermost)?).cloned()
    }
}
