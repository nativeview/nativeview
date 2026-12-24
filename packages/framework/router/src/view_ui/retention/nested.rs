//! [`NestedOutlet`]: the outlet of a frame for its nested route.

use std::any::Any;
use std::rc::Rc;

use nativeview_view::{ChildTarget, MountCx, View};

use crate::route::Routable;
use crate::stack::{HistoryMode, NavigationError, RouteEntry};
use crate::view_ui::back::use_back_gesture_state;
use crate::view_ui::elements::wrap_outlet_devtools;
use crate::view_ui::nav::{try_use_route_scope, Destination, RouteOps, RoutePart, RouteScope};
use crate::view_ui::RouteRenderer;

use super::outlet::{OutletSource, RetainedOutlet, ScreenBuilder};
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
        }
    }

    /// Configures how inactive pages are retained, like
    /// [`RouterProvider::retention`](crate::RouterProvider::retention).
    #[inline]
    pub fn retention(mut self, policy: RetentionPolicy) -> Self {
        self.retention = policy;
        self
    }

    screen_builders!();
}

impl<P: Routable, R: Routable> View for NestedOutlet<P, R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = try_use_route_scope::<P>()
            .expect("nested Outlet mounted outside a screen of its parent route");
        let part = self.part;
        let nested_entry = move |mut entry: RouteEntry<P>| {
            let route = part(&mut entry.route)?.clone();
            let views = entry.views.get(1..).filter(|v| !v.is_empty())?.to_vec();
            Some(RouteEntry { entry_id: entry.entry_id, route, views })
        };
        RetainedOutlet {
            source: OutletSource {
                entry: Rc::new(move || nested_entry(parent.entry.get())),
                previous: Rc::new(|| None),
                tab_views: Rc::new(Vec::new),
                ops_for: Rc::new(move |view| Rc::new(NestedOps { parent, part, view })),
                scroll: None,
            },
            screens: ScreenBuilder {
                renderer: self.renderer,
                boundaries: self.boundaries,
                wrap_devtools: wrap_outlet_devtools::<R>,
            },
            policy: self.retention,
            edge_swipe: None,
            gesture: use_back_gesture_state(),
        }
        .mount(cx, target);
    }
}

/// Operations of a nested screen: those of its parent, on its part of the parent's route.
struct NestedOps<P: Routable, R: Routable> {
    parent: RouteScope<P>,
    part: RoutePart<P, R>,
    view: u64,
}

impl<P: Routable, R: Routable> NestedOps<P, R> {
    fn whole(&self, route: &R) -> Option<P> {
        let mut whole = self.parent.entry.with_untracked(|e| e.route.clone());
        *(self.part)(&mut whole)? = route.clone();
        Some(whole)
    }
}

impl<P: Routable, R: Routable> RouteOps<R> for NestedOps<P, R> {
    fn href(&self, route: &R) -> String {
        self.whole(route).map_or_else(|| route.to_path(), |whole| self.parent.ops().href(&whole))
    }

    fn navigate(&self, route: R, to: Destination) -> Result<(), NavigationError> {
        let whole = self.whole(&route).ok_or(NavigationError::NotShown)?;
        self.parent.ops().navigate(whole, to)
    }

    fn edit(&self, mode: HistoryMode, f: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        if self.parent.entry.with_untracked(|e| e.views.get(1) != Some(&self.view)) {
            return Err(NavigationError::NotShown);
        }
        self.parent.ops().edit(mode, &mut |whole| {
            if let Some(route) = (self.part)(whole) {
                f(route);
            }
        })
    }

    fn part_of(&self, outermost: &dyn Any) -> Option<R> {
        (self.part)(&mut self.parent.ops().part_of(outermost)?).cloned()
    }
}
