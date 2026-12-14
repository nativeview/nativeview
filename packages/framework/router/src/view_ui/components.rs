//! Declarative `nativeview-view` router provider components: [`RouterProvider`] and [`Tabs`].

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, on_cleanup, provide_context_in_scope,
    use_local_from, FlatStr, LocalSignal, ScopeId, Signal,
};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

#[cfg(feature = "devtools")]
use crate::deeplink::DeepLinkConfig;
#[cfg(feature = "devtools")]
use crate::devtools::attach_global_devtools_plugin;
use crate::gesture::EdgeSwipeConfig;
use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::drain::{deep_link_builders, DeepLinkSetup};
use crate::route::Routable;
use crate::stack::RouterState;
use crate::tabs::{TabRouterState, TabSpec};
use crate::web::{HistoryBackend, WebHistoryAdapter};

use super::driver::BoxedGuard;
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use super::mount::install_popstate_drain_hook;
use super::mount::{
    apply_history_initial_or_restored, apply_initial_or_restored, mount_router_subtree,
    SubtreeMount,
};
use super::retention::RetentionPolicy;
use super::{
    Navigator, RouteRenderer, SharedDriver, SharedTabDriver, TabNavigator, WebHistoryNavDriver,
};

type HistoryBuilder<R> = Box<dyn FnOnce(RouterState<R>, Option<&str>) -> SharedDriver<R>>;
type HistoryHook<R> = Box<dyn FnOnce(ScopeId, Navigator<R>, &SharedDriver<R>)>;

/// Provides a stack + modal [`RouterState<R>`], [`Navigator<R>`], [`Outlet`], and optional
/// [`ModalHost`] renderer to its subtree.
///
/// Rehydrates its [`super::NavDriver`] from the flat `StateSlab` route URI signal via
/// [`use_local_from`] and runs [`super::NavDriver::teardown`] inside [`on_cleanup`] when the
/// provider's scope disposes.
pub struct RouterProvider<R: Routable> {
    router_state: RouterState<R>,
    history_builder: Option<HistoryBuilder<R>>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    history_hook: Option<HistoryHook<R>>,
    deep_links: DeepLinkSetup<R>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    retention: RetentionPolicy,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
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
            history_hook: None,
            deep_links: DeepLinkSetup::default(),
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            retention: RetentionPolicy::default_for_router(),
            system_back: true,
            edge_swipe: None,
            #[cfg(feature = "devtools")]
            devtools_attach: None,
            child: None,
        }
    }

    /// Attaches a [`WebHistoryAdapter<R, H>`] synchronizing transitions and `popstate` with `H`
    /// while preserving any pre-configured [`RouterState<R>`] history stack and guards.
    pub fn with_history<H: HistoryBackend + 'static>(
        mut self,
        mut adapter: WebHistoryAdapter<R, H>,
    ) -> Self {
        self.history_builder = Some(Box::new(move |mut router, hydrated_uri| {
            apply_history_initial_or_restored(&mut router, &mut adapter, hydrated_uri);
            Rc::new(RefCell::new(WebHistoryNavDriver::new(router, adapter)))
        }));
        self.history_hook = None;
        self
    }

    /// Attaches a `wasm32` [`crate::BrowserHistoryBackend`] with automatic `popstate` listener
    /// registration (waking the surface loop and draining inside the entered runtime) and RAII
    /// teardown via [`on_cleanup`], while preserving any pre-configured [`RouterState<R>`] stack
    /// and guards.
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub fn with_browser_history(
        mut self,
        base_path: impl Into<String>,
    ) -> Result<Self, crate::WebHistoryError> {
        let backend = crate::BrowserHistoryBackend::new()?;
        let adapter = WebHistoryAdapter::new(base_path.into(), backend);
        let shared_adapter: Rc<RefCell<Option<WebHistoryAdapter<R, crate::BrowserHistoryBackend>>>> =
            Rc::new(RefCell::new(Some(adapter)));
        let for_factory = Rc::clone(&shared_adapter);
        type SharedBrowserDriver<R> =
            Rc<RefCell<WebHistoryNavDriver<R, crate::BrowserHistoryBackend>>>;
        let shared_driver_slot: Rc<RefCell<Option<SharedBrowserDriver<R>>>> =
            Rc::new(RefCell::new(None));
        let slot_for_factory = Rc::clone(&shared_driver_slot);

        self.history_builder = Some(Box::new(move |mut router, hydrated_uri| {
            let mut adapter = for_factory
                .borrow_mut()
                .take()
                .expect("browser history adapter consumed once");
            apply_history_initial_or_restored(&mut router, &mut adapter, hydrated_uri);
            let driver = Rc::new(RefCell::new(
                WebHistoryNavDriver::new(router, adapter).with_teardown(|ad| {
                    ad.backend_mut().unregister_popstate();
                }),
            ));
            *slot_for_factory.borrow_mut() = Some(Rc::clone(&driver));
            driver as SharedDriver<R>
        }));

        self.history_hook = Some(Box::new(move |router_scope, nav, _driver| {
            if let Some(concrete) = shared_driver_slot.borrow().as_ref() {
                let (pending, waker) = install_popstate_drain_hook(router_scope, nav);
                if let Err(err) = concrete
                    .borrow_mut()
                    .adapter_mut()
                    .backend_mut()
                    .register_popstate(move || {
                        pending.set(true);
                        waker.wake();
                    })
                {
                    web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&format!(
                        "[nativeview-router] failed to register popstate listener: {err}"
                    )));
                }
            }
        }));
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

    /// Configures the modal overlay renderer consumed by [`ModalHost`].
    pub fn with_modal<MV: View + 'static>(
        mut self,
        render_modal: impl Fn(&R) -> MV + 'static,
    ) -> Self {
        self.render_modal = Some(RouteRenderer::new(render_modal));
        self
    }

    /// Registers an additional cleanup callback invoked when this router scope disposes.
    pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
        self.on_dispose = Some(Box::new(f));
        self
    }

    /// Configures how inactive route entries are retained (`Unmount`, `KeepStack`, or `KeepTabs`).
    ///
    /// Defaults to `KeepStack { max_alive: 8 }` on native platforms and `Unmount` on `wasm32`
    /// (with dehydrated `StateSlab` snapshots always active on every platform).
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

    /// Enables interactive leading-edge swipe-back gestures on [`Outlet`] with `config`.
    #[inline]
    pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
        self.edge_swipe = Some(config);
        self
    }

    /// Sets an explicit child layout shell (containing [`Outlet`] / [`ModalHost`]).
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
            // Empty sentinel distinguishes cold load (`""`) from a real `StateSlab` snapshot value
            // (e.g. `"/"` when the snapshot restored `Home` while the browser URL is `/other`).
            let route_uri: Signal<FlatStr> = Signal::new_in_scope(router_scope, String::new());
            let rev: Signal<u64> = Signal::new_in_scope(router_scope, 0);

            let mut router_state = self.router_state;
            for g in self.guards {
                router_state.add_guard(BoxedGuard(g));
            }
            let history_builder = self.history_builder;
            let driver: LocalSignal<SharedDriver<R>> = use_local_from(route_uri, |restored_uri| {
                let hydrated = (!restored_uri.is_empty()).then_some(restored_uri);
                if let Some(build_history) = history_builder {
                    build_history(router_state, hydrated)
                } else {
                    apply_initial_or_restored(&mut router_state, hydrated);
                    Rc::new(RefCell::new(router_state))
                }
            });

            // Sync `route_uri` with the final post-guard / post-history initial route.
            let shared_driver = driver.with_untracked(Rc::clone);
            let actual_uri = shared_driver.borrow().current_route().to_path();
            let _ = route_uri.set_str(&actual_uri);

            let nav = Navigator {
                driver,
                rev,
                route_uri,
            };

            if let Some(hook) = self.history_hook {
                hook(router_scope, nav, &shared_driver);
            }

            // Navigation contexts exist before the first drain, so `on_notification_event` hooks
            // can use `use_router()`; the subtree mounts after it and renders the linked route.
            provide_context_in_scope(router_scope, nav);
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
                    retention: self.retention,
                    system_back: self.system_back,
                    edge_swipe: self.edge_swipe,
                    child: self.child,
                },
                cx,
                target,
            );
        });
    }
}

/// Provides a multi-tab [`TabRouterState<T, R>`], [`Navigator<R>`], [`TabNavigator<T, R>`],
/// [`Outlet`], and optional [`ModalHost`] renderer to its subtree.
pub struct Tabs<T: Copy + Eq + Ord + Debug + 'static, R: Routable> {
    tab_state: TabRouterState<T, R>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    deep_links: DeepLinkSetup<R>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    retention: RetentionPolicy,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
    #[cfg(feature = "devtools")]
    devtools_attach: Option<Option<DeepLinkConfig>>,
    child: Option<AnyView>,
}

impl<T: Copy + Eq + Ord + Debug + 'static, R: Routable> Tabs<T, R> {
    /// Creates a multi-tab router provider from `tabs` and `initial_tab`.
    pub fn new<V: View + 'static>(
        tabs: Vec<TabSpec<T, R>>,
        initial_tab: T,
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        let state = TabRouterState::with_specs(tabs, initial_tab)
            .expect("Tabs requires valid non-empty tabs containing initial_tab");
        Self::with_state(state, render)
    }

    /// Creates a multi-tab router provider backed by a pre-configured [`TabRouterState<T, R>`].
    pub fn with_state<V: View + 'static>(
        state: TabRouterState<T, R>,
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        Self {
            tab_state: state,
            guards: Vec::new(),
            deep_links: DeepLinkSetup::default(),
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            retention: RetentionPolicy::default_for_tabs(),
            system_back: true,
            edge_swipe: None,
            #[cfg(feature = "devtools")]
            devtools_attach: None,
            child: None,
        }
    }

    /// Registers a synchronous [`NavigationGuard`] shared across all tabs and modals before
    /// initial route evaluation and before children mount.
    pub fn with_guard(mut self, guard: impl NavigationGuard<R> + 'static) -> Self {
        self.guards.push(Box::new(guard));
        self
    }

    /// Registers a synchronous closure guard shared across all tabs and modals before initial
    /// route evaluation and before children mount.
    pub fn with_guard_fn<F>(self, f: F) -> Self
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.with_guard(guard_fn(f))
    }

    deep_link_builders!();

    /// Configures the modal overlay renderer consumed by [`ModalHost`].
    pub fn with_modal<MV: View + 'static>(
        mut self,
        render_modal: impl Fn(&R) -> MV + 'static,
    ) -> Self {
        self.render_modal = Some(RouteRenderer::new(render_modal));
        self
    }

    /// Registers a cleanup callback invoked when this tab router scope disposes.
    pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
        self.on_dispose = Some(Box::new(f));
        self
    }

    /// Configures how inactive tab route entries are retained (`KeepTabs` by default).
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

    /// Enables interactive leading-edge swipe-back gestures on [`Outlet`] with `config`.
    #[inline]
    pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
        self.edge_swipe = Some(config);
        self
    }

    /// Sets an explicit child layout shell (e.g. tab bar + [`Outlet`] + [`ModalHost`]).
    pub fn child<CV: View + 'static>(mut self, child: CV) -> Self {
        self.child = Some(AnyView::new(child));
        self
    }

    /// Registers the runtime `"nv.router"` DevTools plugin automatically while this tab router is
    /// mounted (`devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn with_devtools(mut self) -> Self {
        self.devtools_attach = Some(None);
        self
    }

    /// Registers the runtime `"nv.router"` DevTools plugin with `config` for `test_deeplink`
    /// inspection while this tab router is mounted (`devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn with_devtools_deeplink(mut self, config: DeepLinkConfig) -> Self {
        self.devtools_attach = Some(Some(config));
        self
    }
}

impl<T: Copy + Eq + Ord + Debug + 'static, R: Routable> View for Tabs<T, R> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(router_scope) = create_child_scope(parent_scope) else {
            return;
        };

        in_scope(router_scope, || {
            let route_uri: Signal<FlatStr> = Signal::new_in_scope(router_scope, String::new());
            let active_tab_index: Signal<u32> = Signal::new_in_scope(router_scope, u32::MAX);
            let rev: Signal<u64> = Signal::new_in_scope(router_scope, 0);

            let mut tab_state = self.tab_state;
            for g in self.guards {
                tab_state.add_guard(BoxedGuard(g));
            }
            let restored_tab_raw = active_tab_index.peek();
            let tab_state_sig: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>> =
                use_local_from(route_uri, |restored_uri| {
                    let hydrated_uri = (!restored_uri.is_empty()).then_some(restored_uri);
                    let hydrated_tab =
                        (restored_tab_raw != u32::MAX).then_some(restored_tab_raw as usize);

                    let mut tab_switch_blocked = false;
                    if let Some(idx) = hydrated_tab
                        && idx != tab_state.active_tab_index()
                        && idx < tab_state.tab_count()
                        && tab_state.switch_tab_by_index(idx).is_err()
                    {
                        tab_switch_blocked = true;
                    }

                    if !tab_switch_blocked
                        && let Some(uri) = hydrated_uri
                        && let Some(restored) = R::parse_uri(uri)
                    {
                        if !tab_state.guards().is_empty()
                            || &restored != tab_state.current_route()
                        {
                            let _ = tab_state.replace(restored);
                        }
                    } else if !tab_state.guards().is_empty() {
                        let initial = tab_state.current_route().clone();
                        let _ = tab_state.replace(initial);
                    }

                    Rc::new(RefCell::new(tab_state))
                });

            let shared_tab = tab_state_sig.with_untracked(Rc::clone);
            let (actual_uri, actual_tab_idx) = {
                let borrowed = shared_tab.borrow();
                (
                    borrowed.current_route().to_path(),
                    borrowed.active_tab_index() as u32,
                )
            };
            let _ = route_uri.set_str(&actual_uri);
            active_tab_index.set(actual_tab_idx);

            let driver_sig: LocalSignal<SharedDriver<R>> = LocalSignal::new_in_scope(
                router_scope,
                Rc::new(RefCell::new(SharedTabDriver(Rc::clone(&shared_tab)))) as SharedDriver<R>,
            );

            let nav = Navigator {
                driver: driver_sig,
                rev,
                route_uri,
            };
            let tab_nav = TabNavigator {
                state: tab_state_sig,
                rev,
                route_uri,
                active_tab_index,
            };

            provide_context_in_scope(router_scope, nav);
            provide_context_in_scope(router_scope, tab_nav);
            self.deep_links.install(move |route| {
                let _ = tab_nav.apply_deep_link(route);
            });

            if let Some(cb) = self.on_dispose {
                on_cleanup(cb);
            }

            #[cfg(feature = "devtools")]
            if let Some(deeplink_cfg) = self.devtools_attach {
                let shared_driver = driver_sig.with_untracked(Rc::clone);
                attach_global_devtools_plugin(router_scope, shared_driver, deeplink_cfg, move || {
                    tab_nav.notify_external_sync();
                });
            }

            mount_router_subtree(
                router_scope,
                nav,
                SubtreeMount {
                    render: self.render,
                    render_modal: self.render_modal,
                    retention: self.retention,
                    system_back: self.system_back,
                    edge_swipe: self.edge_swipe,
                    child: self.child,
                },
                cx,
                target,
            );
        });
    }
}
