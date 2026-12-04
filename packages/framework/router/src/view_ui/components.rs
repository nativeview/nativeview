//! Declarative `nativeview-view` router provider components: [`RouterProvider`] and [`Tabs`]
//! (alias [`TabRouterProvider`]).

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, on_cleanup, provide_context_in_scope,
    use_local_from, FlatStr, LocalSignal, Signal,
};
use nativeview_view::{AnyView, ChildTarget, MountCx, View};

use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::RouterState;
use crate::tabs::{TabRouterState, TabSpec};
use crate::web::{HistoryBackend, WebHistoryAdapter};

use super::elements::{make_modal_context, make_outlet_context, ModalHost, Outlet};
use super::{
    Navigator, RouteRenderer, SharedDriver, SharedTabDriver, TabNavigator, WebHistoryNavDriver,
};

type DriverFactory<R> = Box<dyn FnOnce(&str) -> SharedDriver<R>>;
type HistoryHook<R> = Box<dyn FnOnce(Navigator<R>, &SharedDriver<R>)>;

/// Provides a stack + modal [`RouterState<R>`], [`Navigator<R>`], [`Outlet`], and optional
/// [`ModalHost`] renderer to its subtree.
///
/// Rehydrates its [`NavDriver`] from the flat `StateSlab` route URI signal via [`use_local_from`]
/// and runs [`NavDriver::teardown`] inside [`on_cleanup`] when the provider's scope disposes.
pub struct RouterProvider<R: Routable> {
    initial_uri: String,
    driver_factory: DriverFactory<R>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    history_hook: Option<HistoryHook<R>>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    child: Option<AnyView>,
}

impl<R: Routable> RouterProvider<R> {
    /// Creates a [`RouterProvider`] rooted at `initial` with route renderer `render`.
    pub fn new<V: View + 'static>(initial: R, render: impl Fn(&R) -> V + 'static) -> Self {
        let initial_uri = initial.to_path();
        Self {
            initial_uri,
            driver_factory: Box::new(move |restored_uri| {
                let start_route = R::parse_uri(restored_uri).unwrap_or(initial);
                Rc::new(RefCell::new(RouterState::new(start_route)))
            }),
            guards: Vec::new(),
            history_hook: None,
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            child: None,
        }
    }

    /// Creates a [`RouterProvider`] backed by a pre-configured [`RouterState<R>`].
    pub fn with_state<V: View + 'static>(
        state: RouterState<R>,
        render: impl Fn(&R) -> V + 'static,
    ) -> Self {
        let initial_uri = state.current_route().to_path();
        Self {
            initial_uri,
            driver_factory: Box::new(move |restored_uri| {
                let mut router = state;
                if let Some(restored) = R::parse_uri(restored_uri)
                    && &restored != router.current_route()
                {
                    let _ = router.replace(restored);
                }
                Rc::new(RefCell::new(router))
            }),
            guards: Vec::new(),
            history_hook: None,
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            child: None,
        }
    }

    /// Attaches a [`WebHistoryAdapter<R, H>`] synchronizing transitions and `popstate` with `H`.
    pub fn with_history<H: HistoryBackend + 'static>(
        mut self,
        initial: R,
        mut adapter: WebHistoryAdapter<R, H>,
    ) -> Self {
        let initial_uri = adapter
            .initial_route()
            .as_ref()
            .map(Routable::to_path)
            .unwrap_or_else(|| initial.to_path());
        self.initial_uri = initial_uri;
        self.driver_factory = Box::new(move |restored_uri| {
            let mut router = RouterState::new(initial);
            if let Some(restored) = R::parse_uri(restored_uri)
                && &restored != router.current_route()
            {
                let _ = router.replace(restored);
                adapter.sync_replace(router.current_route());
            } else {
                let _ = adapter.apply_initial_route(&mut router);
            }
            Rc::new(RefCell::new(WebHistoryNavDriver::new(router, adapter)))
        });
        self
    }

    /// Attaches a `wasm32` [`crate::BrowserHistoryBackend`] with automatic `popstate` listener
    /// registration and RAII teardown via [`on_cleanup`].
    #[cfg(target_arch = "wasm32")]
    pub fn with_browser_history(
        mut self,
        initial: R,
        base_path: impl Into<String>,
    ) -> Result<Self, crate::WebHistoryError> {
        let backend = crate::BrowserHistoryBackend::new()?;
        let adapter = WebHistoryAdapter::new(base_path.into(), backend);
        let initial_uri = adapter
            .initial_route()
            .as_ref()
            .map(Routable::to_path)
            .unwrap_or_else(|| initial.to_path());
        self.initial_uri = initial_uri;
        let shared_adapter: Rc<RefCell<Option<WebHistoryAdapter<R, crate::BrowserHistoryBackend>>>> =
            Rc::new(RefCell::new(Some(adapter)));
        let for_factory = Rc::clone(&shared_adapter);
        let shared_driver_slot: Rc<
            RefCell<Option<Rc<RefCell<WebHistoryNavDriver<R, crate::BrowserHistoryBackend>>>>>,
        > = Rc::new(RefCell::new(None));
        let slot_for_factory = Rc::clone(&shared_driver_slot);

        self.driver_factory = Box::new(move |restored_uri| {
            let mut adapter = for_factory
                .borrow_mut()
                .take()
                .expect("browser history adapter consumed once");
            let mut router = RouterState::new(initial);
            if let Some(restored) = R::parse_uri(restored_uri)
                && &restored != router.current_route()
            {
                let _ = router.replace(restored);
                adapter.sync_replace(router.current_route());
            } else {
                let _ = adapter.apply_initial_route(&mut router);
            }
            let driver = Rc::new(RefCell::new(
                WebHistoryNavDriver::new(router, adapter).with_teardown(|ad| {
                    ad.backend_mut().unregister_popstate();
                }),
            ));
            *slot_for_factory.borrow_mut() = Some(Rc::clone(&driver));
            driver as SharedDriver<R>
        });

        self.history_hook = Some(Box::new(move |nav, _driver| {
            if let Some(concrete) = shared_driver_slot.borrow().as_ref() {
                let _ = concrete.borrow_mut().adapter_mut().backend_mut().register_popstate(
                    move || {
                        let _ = nav.handle_popstate();
                    },
                );
            }
        }));
        Ok(self)
    }

    /// Registers a synchronous [`NavigationGuard`] on this router before children mount.
    pub fn with_guard(mut self, guard: impl NavigationGuard<R> + 'static) -> Self {
        self.guards.push(Box::new(guard));
        self
    }

    /// Registers a synchronous closure guard on this router before children mount.
    pub fn with_guard_fn<F>(self, f: F) -> Self
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.with_guard(guard_fn(f))
    }

    /// Configures the modal overlay renderer consumed by [`ModalHost`].
    pub fn with_modal<MV: View + 'static>(mut self, render_modal: impl Fn(&R) -> MV + 'static) -> Self {
        self.render_modal = Some(RouteRenderer::new(render_modal));
        self
    }

    /// Registers an additional cleanup callback invoked when this router scope disposes.
    pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
        self.on_dispose = Some(Box::new(f));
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
            let route_uri: Signal<FlatStr> =
                Signal::new_in_scope(router_scope, self.initial_uri);
            let rev: Signal<u64> = Signal::new_in_scope(router_scope, 0);

            let driver_factory = self.driver_factory;
            let guards = self.guards;
            let driver: LocalSignal<SharedDriver<R>> = use_local_from(route_uri, |restored_uri| {
                let shared = driver_factory(restored_uri);
                {
                    let mut d = shared.borrow_mut();
                    for g in guards {
                        d.add_guard_boxed(g);
                    }
                }
                shared
            });

            // Re-sync `route_uri` with the final post-guard / post-history initial route.
            let shared_driver = driver.with_untracked(Rc::clone);
            let actual_uri = shared_driver.borrow().current_route().to_path();
            let _ = route_uri.set_str(&actual_uri);

            let nav = Navigator {
                driver,
                rev,
                route_uri,
            };

            if let Some(hook) = self.history_hook {
                hook(nav, &shared_driver);
            }

            let driver_for_cleanup = Rc::clone(&shared_driver);
            let user_dispose = self.on_dispose;
            on_cleanup(move || {
                driver_for_cleanup.borrow_mut().teardown();
                if let Some(cb) = user_dispose {
                    cb();
                }
            });

            provide_context_in_scope(router_scope, nav);
            provide_context_in_scope(
                router_scope,
                make_outlet_context(router_scope, nav, self.render),
            );
            let has_modal = self.render_modal.is_some();
            if let Some(modal_renderer) = self.render_modal {
                provide_context_in_scope(
                    router_scope,
                    make_modal_context(router_scope, nav, modal_renderer),
                );
            }

            match self.child {
                Some(child) => child.mount(cx, target),
                None if has_modal => (Outlet::new(), ModalHost::new()).mount(cx, target),
                None => Outlet::new().mount(cx, target),
            }
        });
    }
}

type TabStateFactory<T, R> = Box<dyn FnOnce(&str) -> Rc<RefCell<TabRouterState<T, R>>>>;

/// Provides a multi-tab [`TabRouterState<T, R>`], [`Navigator<R>`], [`TabNavigator<T, R>`],
/// [`Outlet`], and optional [`ModalHost`] renderer to its subtree.
pub struct Tabs<T: Copy + Eq + Ord + Debug + 'static, R: Routable> {
    initial_uri: String,
    tab_state_factory: TabStateFactory<T, R>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    on_dispose: Option<Box<dyn FnOnce()>>,
    render: RouteRenderer<R>,
    render_modal: Option<RouteRenderer<R>>,
    child: Option<AnyView>,
}

/// Alias for [`Tabs`] matching [`crate::dioxus_ui::TabRouterProvider`].
pub type TabRouterProvider<T, R> = Tabs<T, R>;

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
        let initial_uri = state.current_route().to_path();
        Self {
            initial_uri,
            tab_state_factory: Box::new(move |restored_uri| {
                let mut tab_state = state;
                if let Some(restored) = R::parse_uri(restored_uri)
                    && &restored != tab_state.current_route()
                {
                    let _ = tab_state.replace(restored);
                }
                Rc::new(RefCell::new(tab_state))
            }),
            guards: Vec::new(),
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            child: None,
        }
    }

    /// Registers a synchronous [`NavigationGuard`] shared across all tabs and modals.
    pub fn with_guard(mut self, guard: impl NavigationGuard<R> + 'static) -> Self {
        self.guards.push(Box::new(guard));
        self
    }

    /// Registers a synchronous closure guard shared across all tabs and modals.
    pub fn with_guard_fn<F>(self, f: F) -> Self
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.with_guard(guard_fn(f))
    }

    /// Configures the modal overlay renderer consumed by [`ModalHost`].
    pub fn with_modal<MV: View + 'static>(mut self, render_modal: impl Fn(&R) -> MV + 'static) -> Self {
        self.render_modal = Some(RouteRenderer::new(render_modal));
        self
    }

    /// Registers a cleanup callback invoked when this tab router scope disposes.
    pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
        self.on_dispose = Some(Box::new(f));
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
            let route_uri: Signal<FlatStr> =
                Signal::new_in_scope(router_scope, self.initial_uri);
            let rev: Signal<u64> = Signal::new_in_scope(router_scope, 0);

            let state_factory = self.tab_state_factory;
            let guards = self.guards;
            let tab_state_sig: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>> =
                use_local_from(route_uri, |restored_uri| {
                    let shared = state_factory(restored_uri);
                    {
                        let mut s = shared.borrow_mut();
                        for g in guards {
                            s.add_guard(super::BoxedGuard(g));
                        }
                    }
                    shared
                });

            let shared_tab = tab_state_sig.with_untracked(Rc::clone);
            let actual_uri = shared_tab.borrow().current_route().to_path();
            let _ = route_uri.set_str(&actual_uri);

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
            };

            if let Some(cb) = self.on_dispose {
                on_cleanup(cb);
            }

            provide_context_in_scope(router_scope, nav);
            provide_context_in_scope(router_scope, tab_nav);
            provide_context_in_scope(
                router_scope,
                make_outlet_context(router_scope, nav, self.render),
            );
            let has_modal = self.render_modal.is_some();
            if let Some(modal_renderer) = self.render_modal {
                provide_context_in_scope(
                    router_scope,
                    make_modal_context(router_scope, nav, modal_renderer),
                );
            }

            match self.child {
                Some(child) => child.mount(cx, target),
                None if has_modal => (Outlet::new(), ModalHost::new()).mount(cx, target),
                None => Outlet::new().mount(cx, target),
            }
        });
    }
}
