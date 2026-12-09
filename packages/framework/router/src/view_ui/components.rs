//! Declarative `nativeview-view` router provider components: [`RouterProvider`] and [`Tabs`].

#[cfg(target_arch = "wasm32")]
use std::cell::Cell;
use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_host_services::ServiceSlots;
#[cfg(target_arch = "wasm32")]
use nativeview_reactive::{current_surface_waker, register_drain_hook, SurfaceWaker};
use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, on_cleanup, provide_context_in_scope,
    use_local_from, FlatStr, LocalSignal, ScopeId, Signal,
};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

use crate::deeplink::DeepLinkConfig;
use crate::gesture::EdgeSwipeConfig;
use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::linking_drain::install_deep_link_drain;
use crate::route::Routable;
use crate::stack::RouterState;
use crate::tabs::{TabRouterState, TabSpec};
use crate::web::{HistoryBackend, WebHistoryAdapter};

use super::back::{BackGestureState, SystemBackBridge};
use super::driver::BoxedGuard;
use super::elements::{make_modal_context, make_outlet_context, ModalHost, Outlet};
use super::hero::HeroRegistry;
use super::{
    Navigator, RouteRenderer, SharedDriver, SharedTabDriver, TabNavigator, WebHistoryNavDriver,
};

struct SubtreeMount<R: Routable> {
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
    child: Option<AnyView>,
}

/// Provides shared navigation contexts (`Navigator`, `BackGestureState`, `HeroRegistry`, `Outlet`,
/// optional `ModalHost`) and mounts `SystemBackBridge` plus the router subtree.
fn mount_router_subtree<R: Routable>(
    router_scope: ScopeId,
    nav: Navigator<R>,
    subtree: SubtreeMount<R>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
) {
    let gesture = BackGestureState::new_in_scope(
        router_scope,
        subtree.edge_swipe.unwrap_or_default(),
    );
    let hero = HeroRegistry::new_in_scope(router_scope);
    provide_context_in_scope(router_scope, nav);
    provide_context_in_scope(router_scope, gesture);
    provide_context_in_scope(router_scope, hero);
    provide_context_in_scope(
        router_scope,
        make_outlet_context(
            router_scope,
            nav,
            subtree.render,
            subtree.edge_swipe.is_some(),
            gesture,
        ),
    );
    let has_modal = subtree.render_modal.is_some();
    if let Some(modal_renderer) = subtree.render_modal {
        provide_context_in_scope(
            router_scope,
            make_modal_context(router_scope, nav, modal_renderer),
        );
    }

    if subtree.system_back {
        SystemBackBridge::new(router_scope, nav, gesture).mount(cx, target);
    }
    match subtree.child {
        Some(child) => child.mount(cx, target),
        None if has_modal => (Outlet::new(), ModalHost::new()).mount(cx, target),
        None => Outlet::new().mount(cx, target),
    }
}

type HistoryBuilder<R> = Box<dyn FnOnce(RouterState<R>, Option<&str>) -> SharedDriver<R>>;
type HistoryHook<R> = Box<dyn FnOnce(ScopeId, Navigator<R>, &SharedDriver<R>)>;

/// Evaluates initial/restored routing on a plain [`RouterState`] AFTER all guards are attached.
fn apply_initial_or_restored<R: Routable>(
    router: &mut RouterState<R>,
    hydrated_uri: Option<&str>,
) {
    if let Some(uri) = hydrated_uri
        && let Some(restored) = R::parse_uri(uri)
    {
        if !router.guards().is_empty() || &restored != router.current_route() {
            let _ = router.replace(restored);
        }
        return;
    }
    if !router.guards().is_empty() {
        let initial = router.current_route().clone();
        let _ = router.replace(initial);
    }
}

/// Evaluates initial/restored routing on a history-backed [`RouterState`] AFTER all guards are
/// attached, preserving `#anchor` fragments and scroll-to-anchor on cold loads while honoring
/// `StateSlab` snapshot rehydration (even when the snapshot restored `initial` while the browser
/// URL points elsewhere).
fn apply_history_initial_or_restored<R: Routable, H: HistoryBackend>(
    router: &mut RouterState<R>,
    adapter: &mut WebHistoryAdapter<R, H>,
    hydrated_uri: Option<&str>,
) {
    if let Some(uri) = hydrated_uri
        && let Some(restored) = R::parse_uri(uri)
    {
        if !router.guards().is_empty() || &restored != router.current_route() {
            let _ = router.replace(restored);
        }
        adapter.sync_replace(router.current_route());
        return;
    }

    if adapter.initial_route_with_anchor().is_some() {
        let _ = adapter.apply_initial_route(router);
    } else if !router.guards().is_empty() {
        let initial = router.current_route().clone();
        let _ = router.replace(initial);
        adapter.sync_replace(router.current_route());
    }
}

/// Installs a pre-poll drain hook bound to `scope` so external `popstate` callbacks (such as
/// browser `window` `"popstate"` firing outside `ReactiveRuntime::enter()`) set `pending` and call
/// `waker.wake()`, deferring `nav.handle_popstate()` safely into the entered runtime on the next
/// `poll_work` cycle.
#[cfg(target_arch = "wasm32")]
pub(crate) fn install_popstate_drain_hook<R: Routable>(
    scope: ScopeId,
    nav: Navigator<R>,
) -> (Rc<Cell<bool>>, SurfaceWaker) {
    let pending = Rc::new(Cell::new(false));
    let pending_for_hook = Rc::clone(&pending);
    let waker = current_surface_waker();
    let _ = register_drain_hook(scope, move || {
        if pending_for_hook.replace(false) {
            let _ = nav.handle_popstate();
        }
    });
    (pending, waker)
}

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
    deep_link_config: Option<DeepLinkConfig>,
    linking_slots: Option<Arc<ServiceSlots>>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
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
            deep_link_config: None,
            linking_slots: None,
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            system_back: true,
            edge_swipe: None,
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
    #[cfg(target_arch = "wasm32")]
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

    /// Configures automatic inbound deep-link draining on mount/rebind (`take_pending_url()`,
    /// bounded to [`crate::MAX_PENDING_URLS`]) and live `url_received` push events.
    pub fn with_deep_links(mut self, config: DeepLinkConfig) -> Self {
        self.deep_link_config = Some(config);
        self
    }

    /// Provides single-binary [`ServiceSlots`] for pending deep-link draining when no Direct-FFI
    /// host is bound (optional: `Arc<ServiceSlots>` in reactive context is also discovered).
    pub fn with_linking_slots(mut self, slots: Arc<ServiceSlots>) -> Self {
        self.linking_slots = Some(slots);
        self
    }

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

            if let Some(dl_config) = self.deep_link_config {
                install_deep_link_drain::<R>(dl_config, self.linking_slots, move |route| {
                    let _ = nav.apply_deep_link(route);
                });
            }

            let driver_for_cleanup = Rc::clone(&shared_driver);
            let user_dispose = self.on_dispose;
            on_cleanup(move || {
                driver_for_cleanup.borrow_mut().teardown();
                if let Some(cb) = user_dispose {
                    cb();
                }
            });

            mount_router_subtree(
                router_scope,
                nav,
                SubtreeMount {
                    render: self.render,
                    render_modal: self.render_modal,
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
    deep_link_config: Option<DeepLinkConfig>,
    linking_slots: Option<Arc<ServiceSlots>>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    system_back: bool,
    edge_swipe: Option<EdgeSwipeConfig>,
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
            deep_link_config: None,
            linking_slots: None,
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            system_back: true,
            edge_swipe: None,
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

    /// Configures automatic inbound deep-link draining on mount/rebind (`take_pending_url()`,
    /// bounded to [`crate::MAX_PENDING_URLS`]) and live `url_received` push events.
    pub fn with_deep_links(mut self, config: DeepLinkConfig) -> Self {
        self.deep_link_config = Some(config);
        self
    }

    /// Provides single-binary [`ServiceSlots`] for pending deep-link draining when no Direct-FFI
    /// host is bound (optional: `Arc<ServiceSlots>` in reactive context is also discovered).
    pub fn with_linking_slots(mut self, slots: Arc<ServiceSlots>) -> Self {
        self.linking_slots = Some(slots);
        self
    }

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

            if let Some(dl_config) = self.deep_link_config {
                install_deep_link_drain::<R>(dl_config, self.linking_slots, move |route| {
                    let _ = tab_nav.apply_deep_link(route);
                });
            }

            if let Some(cb) = self.on_dispose {
                on_cleanup(cb);
            }

            provide_context_in_scope(router_scope, tab_nav);
            mount_router_subtree(
                router_scope,
                nav,
                SubtreeMount {
                    render: self.render,
                    render_modal: self.render_modal,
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
