//! Extended stack actions, offscreen preloading, deep-link hydration, persistence snapshots, and
//! nested navigator bubbling methods on [`Navigator`].

use std::fmt;
use std::rc::Rc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::ServiceSlots;

use crate::deeplink::{
    DeepLinkConfig, DeepLinkError, DeepLinkHydrationError, DeepLinkHydrationLimits, DeepLinkPlan,
    UnmatchedDeepLink,
};
use crate::drain::linking::{drain_matching_routes, drain_matching_routes_with_fallback};
use crate::route::Routable;
use crate::stack::{
    NavDirection, NavigationError, NavigationPath, NavigationTransition, RouteEntry, Step,
};
use crate::web::HistoryArrival;

/// Callback of [`on_history_arrival`](super::super::RouterProvider::on_history_arrival).
pub(crate) type HistoryArrivalFn<R> = Rc<dyn Fn(&HistoryArrival<R>)>;

use super::bubble::{BubbleOutcome, BubbleResult};
use super::lifecycle::ScreenLifecycleHandle;
use super::tabs::TabReselectContext;
use super::{NavResult, Navigator};

/// Why [`Navigator::open_link`] did not open a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenLinkError {
    /// The link does not lead to a place in this app.
    Link(DeepLinkError),
    /// The place exists, but a guard refused to go there.
    Navigation(NavigationError),
}

impl fmt::Display for OpenLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(err) => err.fmt(f),
            Self::Navigation(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for OpenLinkError {}

impl<R: Routable> Navigator<R> {
    /// Returns the authoritative [`NavDirection`] of the most recent committed transition.
    #[inline]
    pub fn last_direction(&self) -> NavDirection {
        self.direction
            .try_with_untracked(|&d| d)
            .unwrap_or(NavDirection::Replace)
    }

    pub(crate) fn set_on_history_arrival(&self, cb: Option<HistoryArrivalFn<R>>) {
        *self.shared().on_history_arrival.borrow_mut() = cb;
    }

    /// Follows the browser to where it is (`popstate`). Returns the new route, or `None` when nothing
    /// changed, a guard refused, or a leave guard asks first.
    pub fn handle_popstate(&self) -> Option<R> {
        self.follow_browser().map(|(done, _)| done.route)
    }

    /// Like [`Self::handle_popstate`], and tells which entry was left and how far away it is. `None`
    /// also when the app itself had sent the browser there, as [`Self::pop`] does after a reload.
    pub fn handle_popstate_arrival(&self) -> Option<HistoryArrival<R>> {
        self.follow_browser()?.1
    }

    fn follow_browser(&self) -> Option<(NavigationTransition<R>, Option<HistoryArrival<R>>)> {
        let driver = self.driver.with_untracked(Rc::clone);
        let attempted = driver.borrow().arrival_route();
        let plan = match driver.borrow_mut().plan_arrival()? {
            Ok(plan) => plan,
            Err(NavigationError::Forbidden) => {
                if let Some(route) = attempted {
                    self.forbidden.set(Some(route));
                }
                return None;
            }
            Err(_) => return None,
        };
        let browser = plan.follows_browser();
        self.go_on(Vec::new(), None, plan, browser).ok()
    }

    /// Navigates to a validated cross-origin HTTP(S) URL via the attached history backend.
    /// Rejects same-origin URLs, relative paths, credentials, and dangerous schemes
    /// (`javascript:`, `vbscript:`, `data:`, etc.).
    pub fn open_external(&self, href: &str) -> bool {
        self.driver
            .with_untracked(Rc::clone)
            .borrow_mut()
            .navigate_external(href)
    }

    pub(crate) fn set_prefetch(&self, prefetch: super::super::prefetch::RouterPrefetch<R>) {
        *self.shared().prefetch.borrow_mut() = Some(prefetch);
    }

    /// Triggers split-chunk and router-level `on_prefetch` warming for `route` (deduplicated per
    /// route within the current navigation revision).
    pub fn prefetch(&self, route: &R) {
        if let Some(rp) = self.shared().prefetch.borrow().clone() {
            rp.prefetch(route);
        } else if let Some(chunk_id) = route.split_chunk_id() {
            nativeview_view::prefetch_split_chunk(chunk_id);
        }
    }

    /// Goes to `route` in a new stack entry tagged with explicit per-instance key `instance_id`
    /// (`get_id` semantics) so pushing duplicate routes creates separate stack & retention slots.
    pub fn push_with_id(&self, route: R, instance_id: impl Into<String>) -> NavResult<R> {
        self.run(Step::PushWithId {
            route,
            instance_id: instance_id.into(),
        })
    }

    /// Pops backward to the nearest entry in `0..=cursor` matching `predicate`, respecting both
    /// synchronous guards and [`super::use_leave_guard`].
    ///
    /// Returns `Err(NavigationError::RouteNotFound)` when no entry matches.
    pub fn pop_to(&self, predicate: impl Fn(&R) -> bool) -> NavResult<R> {
        let index = self
            .with_driver(|d| d.find_pop_to_index(&predicate))
            .ok_or(NavigationError::RouteNotFound)?;
        self.run(Step::PopToIndex(index))
    }

    /// Pops backward to the nearest entry equal to `target`, respecting leave guards.
    pub fn pop_to_route(&self, target: &R) -> NavResult<R> {
        self.pop_to(|r| r == target)
    }

    /// Pops up to `count` entries, clamped cleanly to the root entry (never empties stack below
    /// root) while respecting synchronous guards and [`super::use_leave_guard`].
    pub fn pop_n(&self, count: usize) -> NavResult<R> {
        self.run(Step::PopN(count))
    }

    /// Atomically replaces the active stack with `routes` (single transition, proper retention
    /// eviction, respects guards and [`super::use_leave_guard`]).
    pub fn replace_stack(&self, routes: Vec<R>) -> NavResult<R> {
        self.run(Step::Reset {
            routes,
            modals: Vec::new(),
        })
    }

    /// Alias for [`Self::replace_stack`]: atomically resets the active stack to `routes`.
    pub fn reset(&self, routes: Vec<R>) -> NavResult<R> {
        self.replace_stack(routes)
    }

    /// Atomically replaces the active stack with `routes` and the modal stack with `modals`.
    pub fn reset_with_modals(&self, routes: Vec<R>, modals: Vec<R>) -> NavResult<R> {
        self.run(Step::Reset { routes, modals })
    }

    /// Atomically hydrates a declarative [`DeepLinkPlan`] (synthetic back-stack + modals) with
    /// strict bounds validation and full [`super::use_leave_guard`] protection.
    ///
    /// When `plan.drawer_open == Some(false)`, also closes any open enclosing
    /// [`crate::NavigatorKind::Drawer`] handlers registered in the hierarchy.
    pub fn hydrate_deep_link<T>(
        &self,
        plan: &DeepLinkPlan<R, T>,
        limits: DeepLinkHydrationLimits,
    ) -> Result<crate::NavigationTransition<R>, DeepLinkHydrationError> {
        plan.validate(limits)?;
        let done = self
            .reset_with_modals(plan.stack.clone(), plan.modals.clone())
            .map_err(DeepLinkHydrationError::Navigation)?;
        if plan.drawer_open == Some(false) {
            self.close_enclosing_drawers();
        }
        Ok(done)
    }

    pub(crate) fn close_enclosing_drawers(&self) {
        if let Ok(shared) = self.shared.try_with_untracked(Rc::clone)
            && let Some(node) = shared.node.borrow().clone()
        {
            node.close_enclosing_drawers();
        }
    }

    /// Returns all stack entries strictly behind the current cursor (`0..cursor`, root first) for
    /// back-history menus and derived back-button labels.
    pub fn back_stack_entries(&self) -> Vec<RouteEntry<R>> {
        self.with_driver(|d| d.back_stack_entries())
    }

    /// Captures a versioned [`NavigationPath`] snapshot for cold-restart persistence.
    pub fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        self.with_driver(|d| d.to_navigation_path(schema_version))
    }

    pub(crate) fn set_active_modal_lifecycle(&self, handle: Option<ScreenLifecycleHandle>) {
        if let Ok(shared) = self.shared.try_with_untracked(Rc::clone) {
            *shared.modal_lifecycle.borrow_mut() = handle;
        }
    }

    pub(crate) fn set_tab_reselect(&self, ctx: TabReselectContext) {
        if let Ok(shared) = self.shared.try_with_untracked(Rc::clone) {
            *shared.tab_reselect.borrow_mut() = Some(ctx);
        }
    }

    fn resolve_route_instance_id(&self, route: &R) -> Option<String> {
        self.driver
            .try_with_untracked(Rc::clone)
            .ok()
            .and_then(|d| d.borrow().resolve_instance_id(route))
            .or_else(|| route.route_instance_id().map(std::borrow::Cow::into_owned))
    }

    /// Queues `route` for offscreen pre-mounting/warming inside the active [`crate::Outlet`]
    /// (respecting [`crate::RetentionPolicy`] memory budget & eviction) so pushing it promotes the
    /// warm slot instantaneously without remounting. Also triggers split-chunk & data prefetch.
    pub fn preload(&self, route: R) {
        let Ok(shared) = self.shared.try_with_untracked(Rc::clone) else {
            return;
        };
        self.prefetch(&route);
        let id = self.resolve_route_instance_id(&route);
        shared.preload.enqueue(route, id);
    }

    /// Like [`Self::preload`], tagging the preloaded slot with an explicit per-instance
    /// `instance_id` (`get_id` semantics).
    pub fn preload_with_id(&self, route: R, instance_id: impl Into<String>) {
        let Ok(shared) = self.shared.try_with_untracked(Rc::clone) else {
            return;
        };
        self.prefetch(&route);
        shared.preload.enqueue(route, Some(instance_id.into()));
    }

    /// Returns `true` when `route` is currently warm offscreen or queued for pre-mount.
    pub fn is_preloaded(&self, route: &R) -> bool {
        let Ok(shared) = self.shared.try_with_untracked(Rc::clone) else {
            return false;
        };
        let id = self.resolve_route_instance_id(route);
        shared.preload.is_preloaded(route, id.as_deref())
    }

    /// Returns `true` when `(route, instance_id)` is currently warm offscreen or queued.
    pub fn is_preloaded_with_id(&self, route: &R, instance_id: &str) -> bool {
        let Ok(shared) = self.shared.try_with_untracked(Rc::clone) else {
            return false;
        };
        shared.preload.is_preloaded(route, Some(instance_id))
    }

    /// Returns the number of currently warm offscreen preloaded route slots.
    pub fn preload_count(&self) -> usize {
        self.shared
            .try_with_untracked(Rc::clone)
            .map_or(0, |s| s.preload.warm_count())
    }

    /// Clears pending offscreen preload requests.
    pub fn clear_preloaded(&self) {
        if let Ok(shared) = self.shared.try_with_untracked(Rc::clone) {
            shared.preload.clear_pending();
        }
    }

    /// Attempts `pop_or_dismiss` on this navigator; if already at root, bubbles Back cleanly up
    /// through enclosing parent navigators (`Child Stack -> Parent Tab -> Drawer -> Root Modal
    /// Stack`) with cycle and depth protection.
    pub fn go_back_or_bubble(&self) -> BubbleResult {
        match self.try_local_back() {
            BubbleOutcome::Handled => BubbleResult::Handled,
            BubbleOutcome::Held => BubbleResult::Held,
            BubbleOutcome::Blocked => BubbleResult::Blocked,
            BubbleOutcome::PassThrough => self
                .shared
                .try_with_untracked(Rc::clone)
                .ok()
                .and_then(|shared| shared.node.borrow().clone())
                .map_or(BubbleResult::Unhandled, |node| node.go_back_parent_chain()),
        }
    }

    /// Attempts to parse `uri` as `R` and push locally; if `uri` does not match `R`, bubbles up
    /// through enclosing parent navigators until an ancestor matches and navigates.
    pub fn navigate_uri_or_bubble(&self, uri: &str) -> BubbleResult {
        match self.try_local_navigate_uri(uri) {
            BubbleOutcome::Handled => BubbleResult::Handled,
            BubbleOutcome::Held => BubbleResult::Held,
            BubbleOutcome::Blocked => BubbleResult::Blocked,
            BubbleOutcome::PassThrough => self
                .shared
                .try_with_untracked(Rc::clone)
                .ok()
                .and_then(|shared| shared.node.borrow().clone())
                .map_or(BubbleResult::Unhandled, |node| {
                    node.navigate_uri_parent_chain(uri)
                }),
        }
    }

    pub(crate) fn try_local_back(&self) -> BubbleOutcome {
        if self.driver.try_with_untracked(|_| ()).is_err() {
            return BubbleOutcome::PassThrough;
        }
        match self.pop_or_dismiss() {
            Ok(_) => BubbleOutcome::Handled,
            Err(NavigationError::Held) => BubbleOutcome::Held,
            Err(NavigationError::CannotPopRoot | NavigationError::NoActiveModal) => {
                BubbleOutcome::PassThrough
            }
            Err(_) => BubbleOutcome::Blocked,
        }
    }

    pub(crate) fn try_local_navigate_uri(&self, uri: &str) -> BubbleOutcome {
        if self.driver.try_with_untracked(|_| ()).is_err() {
            return BubbleOutcome::PassThrough;
        }
        let Some(route) = R::parse_uri(uri) else {
            return BubbleOutcome::PassThrough;
        };
        match self.push(route) {
            Ok(_) => BubbleOutcome::Handled,
            Err(NavigationError::Held) => BubbleOutcome::Held,
            Err(_) => BubbleOutcome::Blocked,
        }
    }

    /// The link to `route` for other people and devices.
    ///
    /// In a browser, its address. Elsewhere, what [`DeepLinkConfig::link_for`] makes of the
    /// configuration given to `with_deep_links`; without one, the bare path. [`Self::open_link`]
    /// reads all of them.
    pub fn link_to(&self, route: &R) -> String {
        if let Some(url) = self.with_driver(|d| d.url_for(route)) {
            return url;
        }
        let path = route.to_path();
        let links = &self.shared().links;
        links
            .as_ref()
            .and_then(|links| links.link_for(&path))
            .unwrap_or(path)
    }

    /// The link to the current place: its view, selection and everything else in the address.
    pub fn current_link(&self) -> String {
        self.link_to(&self.current_route())
    }

    /// Goes to the place `link` leads to, as a new history entry.
    pub fn open_link(&self, link: &str) -> Result<NavigationTransition<R>, OpenLinkError> {
        let route = match self.with_driver(|d| d.route_of(link)) {
            Some(route) => route,
            None => {
                let shared = self.shared();
                let default = DeepLinkConfig::new();
                let links = shared.links.as_ref().unwrap_or(&default);
                links
                    .match_uri::<R>(link)
                    .map_err(OpenLinkError::Link)?
                    .route
            }
        };
        self.apply_deep_link(route)
            .map_err(OpenLinkError::Navigation)
    }

    /// Drains up to [`crate::MAX_PENDING_URLS`] pending deep-link URLs (`take_pending_url()`, the
    /// linking queue only) from Direct-FFI or `ServiceSlots`, matches each against `config`, and
    /// applies every matched route via [`Self::apply_deep_link`].
    pub fn drain_pending_deep_links(
        &self,
        config: &DeepLinkConfig,
        host: Option<&DirectHostHandle>,
        slots: Option<&ServiceSlots>,
    ) -> usize {
        drain_matching_routes::<R>(config, host, slots, |route| drop(self.apply_deep_link(route)))
    }

    /// Like [`Self::drain_pending_deep_links`], invoking `on_unmatched` for any URL that fails to
    /// match a compiled-in route; returning `Some(route)` applies that fallback route.
    pub fn drain_pending_deep_links_with_fallback(
        &self,
        config: &DeepLinkConfig,
        host: Option<&DirectHostHandle>,
        slots: Option<&ServiceSlots>,
        on_unmatched: impl FnMut(&UnmatchedDeepLink) -> Option<R>,
    ) -> usize {
        drain_matching_routes_with_fallback::<R>(
            config,
            host,
            slots,
            |route| drop(self.apply_deep_link(route)),
            on_unmatched,
        )
    }
}
