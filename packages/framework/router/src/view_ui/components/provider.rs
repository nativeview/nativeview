//! [`RouterProvider`]: stack + modal router provider component.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, on_cleanup, use_local_from, FlatStr,
    LocalSignal, Signal,
};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

#[cfg(feature = "devtools")]
use crate::deeplink::DeepLinkConfig;
#[cfg(feature = "devtools")]
use crate::devtools::attach_global_devtools_plugin;
use crate::drain::{deep_link_builders, DeepLinkSetup};
use crate::gesture::EdgeSwipeConfig;
use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::route::{Routable, RouteTransition};
use crate::stack::{GetIdFn, PathPersistence, PathStorage, RouterState};
use crate::web::{HistoryBackend, WebHistoryAdapter};

use super::super::driver::BoxedGuard;
use super::super::mount::{
    apply_history_initial_or_restored, apply_initial_or_restored, mount_router_subtree,
    SubtreeMount,
};
use super::super::prefetch::{prefetch_builders, PrefetchFn};
use super::super::retention::{
    screen_builders, RetentionPolicy, ScreenBoundaries, TransitionResolver,
};
use super::super::{Navigator, RouteRenderer, SharedDriver, WebHistoryNavDriver};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use super::attach_history;
use super::HistoryHook;

type HistoryBuilder<R> = Box<dyn FnOnce(RouterState<R>, Option<&str>) -> (SharedDriver<R>, Option<R>)>;

/// Provides a stack + modal [`RouterState<R>`], [`Navigator<R>`], [`crate::Outlet`], and optional
/// [`crate::ModalHost`] renderer to its subtree.
///
/// Rehydrates its [`crate::NavDriver`] from the flat `StateSlab` route URI signal via
/// [`use_local_from`] (or configured [`PathPersistence`] cold-restart storage) and runs
/// [`crate::NavDriver::teardown`] inside [`on_cleanup`] when the provider's scope disposes.
pub struct RouterProvider<R: Routable> {
    router_state: RouterState<R>,
    history_builder: Option<HistoryBuilder<R>>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    get_id: Option<Arc<GetIdFn<R>>>,
    history_hook: Option<HistoryHook<R>>,
    deep_links: DeepLinkSetup<R>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    render_forbidden: Option<RouteRenderer<R>>,
    retention: RetentionPolicy,
    boundaries: ScreenBoundaries,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
    prefetch: Option<PrefetchFn<R>>,
    default_transition: RouteTransition,
    transition_for: Option<TransitionResolver<R>>,
    path_persistence: Option<PathPersistence>,
    #[cfg(feature = "devtools")]
    devtools_attach: Option<Option<DeepLinkConfig>>,
    child: Option<AnyView>,
}

impl<R: Routable> RouterProvider<R> {
    /// Creates a [`RouterProvider`] rooted at `initial` with route renderer `render`.
    pub fn new<V: View + 'static>(initial: R, render: impl Fn(&R) -> V + 'static) -> Self {
        Self::with_state(RouterState::new(initial), render)
    }

    /// Creates a [`RouterProvider`] backed by a pre-configured [`RouterState<R>`].
    pub fn with_state<V: View + 'static>(
        state: RouterState<R>,
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        Self {
            router_state: state,
            history_builder: None,
            guards: Vec::new(),
            get_id: None,
            history_hook: None,
            deep_links: DeepLinkSetup::default(),
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            render_forbidden: None,
            retention: RetentionPolicy::default_for_router(),
            boundaries: ScreenBoundaries::default(),
            system_back: true,
            edge_swipe: None,
            prefetch: None,
            default_transition: RouteTransition::Default,
            transition_for: None,
            path_persistence: None,
            #[cfg(feature = "devtools")]
            devtools_attach: None,
            child: None,
        }
    }

    /// Configures a per-instance identity resolver (`get_id`) distinguishing stack entries and
    /// retention slots (e.g. `/user/1` vs `/user/2` or `/editor?doc=a` vs `/editor?doc=b`).
    pub fn with_get_id(
        mut self,
        get_id: impl Fn(&R) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.get_id = Some(Arc::new(get_id));
        self
    }

    /// Sets the default [`RouteTransition`] applied when a route returns
    /// [`RouteTransition::Default`].
    #[inline]
    pub fn default_transition(mut self, transition: RouteTransition) -> Self {
        self.default_transition = transition;
        self
    }

    /// Configures a per-route [`RouteTransition`] selector overriding route defaults.
    pub fn transition_for(mut self, f: impl Fn(&R) -> RouteTransition + 'static) -> Self {
        self.transition_for = Some(Rc::new(f));
        self
    }

    /// Attaches versioned cold-restart [`crate::NavigationPath`] persistence via [`PathPersistence`].
    /// Corrupt or schema-mismatched payloads fall back gracefully to the initial route.
    pub fn with_path_persistence(mut self, persistence: PathPersistence) -> Self {
        self.path_persistence = Some(persistence);
        self
    }

    /// Convenience builder attaching a [`PathStorage`] backend under `key` and `schema_version`.
    pub fn with_path_storage(
        self,
        key: impl Into<String>,
        schema_version: u32,
        storage: impl PathStorage + 'static,
    ) -> Self {
        self.with_path_persistence(PathPersistence::new(key, schema_version, storage))
    }

    /// Attaches a [`WebHistoryAdapter<R, H>`] synchronizing transitions and `popstate` with `H`
    /// while preserving any pre-configured [`RouterState<R>`] history stack and guards.
    pub fn with_history<H: HistoryBackend + 'static>(
        mut self,
        mut adapter: WebHistoryAdapter<R, H>,
    ) -> Self {
        self.history_builder = Some(Box::new(move |mut router, hydrated_uri| {
            let forbidden = apply_history_initial_or_restored(&mut router, &mut adapter, hydrated_uri);
            (Rc::new(RefCell::new(WebHistoryNavDriver::new(router, adapter))), forbidden)
        }));
        self.history_hook = None;
        self
    }

    /// Attaches a `wasm32` [`crate::BrowserHistoryBackend`] with automatic `popstate` listener
    /// registration and RAII teardown via [`on_cleanup`].
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub fn with_browser_history(
        mut self,
        base_path: impl Into<String>,
    ) -> Result<Self, crate::WebHistoryError> {
        let backend = crate::BrowserHistoryBackend::new()?;
        self = self.with_history(WebHistoryAdapter::new(base_path.into(), backend));
        self.history_hook = Some(Box::new(attach_history));
        Ok(self)
    }

    /// Registers a synchronous [`NavigationGuard`] on this router before initial route evaluation
    /// and before children mount.
    pub fn with_guard(mut self, guard: impl NavigationGuard<R> + 'static) -> Self {
        self.guards.push(Box::new(guard));
        self
    }

    /// Registers a synchronous closure guard on this router before initial route evaluation and
    /// before children mount.
    pub fn with_guard_fn<F>(self, f: F) -> Self
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.with_guard(guard_fn(f))
    }

    deep_link_builders!();
    screen_builders!();
    prefetch_builders!();

    /// Configures the modal overlay renderer consumed by [`crate::ModalHost`].
    pub fn with_modal<MV: View + 'static>(
        mut self,
        render_modal: impl Fn(&R) -> MV + 'static,
    ) -> Self {
        self.render_modal = Some(RouteRenderer::new(render_modal));
        self
    }

    /// Configures a 403 Forbidden fallback view rendered inside [`crate::Outlet`] whenever a guard
    /// denies navigation with [`GuardDecision::Forbidden`].
    pub fn on_forbidden<FV: View + 'static>(
        mut self,
        render_forbidden: impl Fn(&R) -> FV + 'static,
    ) -> Self {
        self.render_forbidden = Some(RouteRenderer::new(render_forbidden));
        self
    }

    /// Registers an additional cleanup callback invoked when this router scope disposes.
    pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
        self.on_dispose = Some(Box::new(f));
        self
    }

    /// Configures how inactive route entries are retained (`Unmount`, `KeepStack`, or `KeepTabs`).
    #[inline]
    pub fn retention(mut self, policy: RetentionPolicy) -> Self {
        self.retention = policy;
        self
    }

    /// Enables or disables automatic system Back interception (`GoBack` / Android Predictive Back
    /// `SceneFact::BackHandler` synced with `can_pop_sync`). Enabled (`true`) by default.
    #[inline]
    pub fn system_back(mut self, enabled: bool) -> Self {
        self.system_back = enabled;
        self
    }

    /// Enables interactive leading-edge swipe-back gestures on [`crate::Outlet`] with `config`.
    #[inline]
    pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
        self.edge_swipe = Some(config);
        self
    }

    /// Sets an explicit child layout shell (containing [`crate::Outlet`] / [`crate::ModalHost`]).
    pub fn child<CV: View + 'static>(mut self, child: CV) -> Self {
        self.child = Some(AnyView::new(child));
        self
    }

    /// Registers the runtime `"nv.router"` DevTools plugin automatically while this provider is
    /// mounted (`devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn with_devtools(mut self) -> Self {
        self.devtools_attach = Some(None);
        self
    }

    /// Registers the runtime `"nv.router"` DevTools plugin with `config` for `test_deeplink`
    /// inspection while this provider is mounted (`devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn with_devtools_deeplink(mut self, config: DeepLinkConfig) -> Self {
        self.devtools_attach = Some(Some(config));
        self
    }
}

impl<R: Routable> View for RouterProvider<R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(router_scope) = create_child_scope(parent_scope) else {
            return;
        };

        in_scope(router_scope, || {
            let route_uri: Signal<FlatStr> = Signal::new_in_scope(router_scope, String::new());

            let mut router_state = self.router_state;
            if let Some(get_id) = self.get_id {
                router_state.set_get_id(get_id);
            }
            if let Some(persist) = &self.path_persistence
                && let Some(bytes) = persist.storage.load(&persist.key)
            {
                let _ = router_state.restore_navigation_path_with_limits(
                    &bytes,
                    persist.schema_version,
                    persist.limits,
                );
            }
            for g in self.guards {
                router_state.add_guard(BoxedGuard(g));
            }
            let history_builder = self.history_builder;
            let initial_forbidden = RefCell::new(None);
            let driver: LocalSignal<SharedDriver<R>> = use_local_from(route_uri, |restored_uri| {
                let hydrated = (!restored_uri.is_empty()).then_some(restored_uri);
                if let Some(build_history) = history_builder {
                    let (drv, forbidden) = build_history(router_state, hydrated);
                    *initial_forbidden.borrow_mut() = forbidden;
                    drv
                } else {
                    *initial_forbidden.borrow_mut() =
                        apply_initial_or_restored(&mut router_state, hydrated);
                    Rc::new(RefCell::new(router_state))
                }
            });

            let shared_driver = driver.with_untracked(Rc::clone);
            let links = self.deep_links.config.clone();
            let nav = Navigator::provide_in_scope(
                router_scope,
                driver,
                route_uri,
                links,
                None,
                initial_forbidden.into_inner(),
            );

            if let Some(hook) = self.history_hook {
                hook(router_scope, nav, &shared_driver);
            }

            self.deep_links.install(move |route| {
                let _ = nav.apply_deep_link(route);
            });

            let driver_for_cleanup = Rc::clone(&shared_driver);
            let user_dispose = self.on_dispose;
            on_cleanup(move || {
                driver_for_cleanup.borrow_mut().teardown();
                if let Some(cb) = user_dispose {
                    cb();
                }
            });

            #[cfg(feature = "devtools")]
            if let Some(deeplink_cfg) = self.devtools_attach {
                attach_global_devtools_plugin(
                    router_scope,
                    Rc::clone(&shared_driver),
                    deeplink_cfg,
                    move || nav.notify_external_sync(),
                );
            }

            mount_router_subtree(
                router_scope,
                nav,
                SubtreeMount {
                    render: self.render,
                    render_modal: self.render_modal,
                    render_forbidden: self.render_forbidden,
                    retention: self.retention,
                    boundaries: self.boundaries,
                    system_back: self.system_back,
                    edge_swipe: self.edge_swipe,
                    prefetch: self.prefetch,
                    default_transition: self.default_transition,
                    transition_for: self.transition_for,
                    path_persistence: self.path_persistence,
                    child: self.child,
                },
                cx,
                target,
            );
        });
    }
}
