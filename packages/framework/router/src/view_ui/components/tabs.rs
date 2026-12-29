//! [`Tabs`]: multi-tab router provider component supporting [`TabHistoryMode`], cold-restart
//! [`PathPersistence`], per-route transitions, and [`crate::use_tab_reselect`].

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, on_cleanup, provide_context_in_scope,
    use_local_from, FlatStr, LocalSignal, Signal,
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
use crate::stack::{GetIdFn, PathPersistence, PathStorage};
use crate::tabs::{TabRouterState, TabSpec};
use crate::web::{HistoryBackend, TabHistoryMode, WebHistoryAdapter};

use super::super::driver::BoxedGuard;
use super::super::mount::{mount_router_subtree, SubtreeMount};
use super::super::nav::TabReselectContext;
use super::super::prefetch::{prefetch_builders, PrefetchFn};
use super::super::retention::{
    screen_builders, RetentionPolicy, ScreenBoundaries, TransitionResolver,
};
use super::super::{Navigator, RouteRenderer, SharedDriver, SharedTabDriver, TabNavigator};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use super::attach_history;
use super::HistoryHook;

type TabBuilder<T, R> =
    Box<dyn FnOnce(Rc<RefCell<TabRouterState<T, R>>>, bool) -> (SharedDriver<R>, Option<R>)>;

/// Provides a multi-tab [`TabRouterState<T, R>`], [`Navigator<R>`], [`TabNavigator<T, R>`],
/// [`crate::Outlet`], and optional [`crate::ModalHost`] renderer to its subtree.
pub struct Tabs<T: Copy + Eq + Ord + Debug + 'static, R: Routable> {
    tab_state: TabRouterState<T, R>,
    history_builder: Option<TabBuilder<T, R>>,
    history_hook: Option<HistoryHook<R>>,
    guards: Vec<Box<dyn NavigationGuard<R>>>,
    get_id: Option<Arc<GetIdFn<R>>>,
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

impl<T: Copy + Eq + Ord + Debug + 'static, R: Routable> Tabs<T, R> {
    /// Keep a chronological browser history across independent tab stacks
    /// ([`TabHistoryMode::PushAll`]). `tab_for` selects the owner of cold links and restored entries.
    pub fn with_history<H: HistoryBackend + 'static>(
        self,
        adapter: WebHistoryAdapter<R, H>,
        tab_for: fn(&R) -> T,
    ) -> Self {
        self.with_history_mode(adapter, tab_for, TabHistoryMode::PushAll)
    }

    /// Synchronize tabs with browser history using an explicit [`TabHistoryMode`]
    /// (`Replace`, `PerTabStack`, or `PushAll`).
    pub fn with_history_mode<H: HistoryBackend + 'static>(
        mut self,
        adapter: WebHistoryAdapter<R, H>,
        tab_for: fn(&R) -> T,
        mode: TabHistoryMode,
    ) -> Self {
        self.history_hook = None;
        self.history_builder = Some(Box::new(move |tabs, hydrated| {
            let (history, forbidden) = crate::web::TabHistory::with_mode(
                adapter,
                &mut tabs.borrow_mut(),
                tab_for,
                hydrated,
                mode,
            );
            (Rc::new(RefCell::new(SharedTabDriver(tabs, Some(history)))), forbidden)
        }));
        self
    }

    /// Listen to browser Back and Forward for the lifetime of these tabs (`PushAll` mode).
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub fn with_browser_history(
        self,
        base_path: impl AsRef<str>,
        tab_for: fn(&R) -> T,
    ) -> Result<Self, crate::WebHistoryError> {
        self.with_browser_history_mode(base_path, tab_for, TabHistoryMode::PushAll)
    }

    /// Listen to browser Back and Forward using an explicit [`TabHistoryMode`].
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub fn with_browser_history_mode(
        self,
        base_path: impl AsRef<str>,
        tab_for: fn(&R) -> T,
        mode: TabHistoryMode,
    ) -> Result<Self, crate::WebHistoryError> {
        let backend = crate::BrowserHistoryBackend::new()?;
        let mut tabs = self.with_history_mode(WebHistoryAdapter::new(base_path, backend), tab_for, mode);
        tabs.history_hook = Some(Box::new(attach_history));
        Ok(tabs)
    }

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
            history_builder: None,
            history_hook: None,
            guards: Vec::new(),
            get_id: None,
            deep_links: DeepLinkSetup::default(),
            on_dispose: None,
            render: RouteRenderer::new(render),
            render_modal: None,
            render_forbidden: None,
            retention: RetentionPolicy::default_for_tabs(),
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

    /// Configures a shared per-instance identity resolver (`get_id`) across all tabs.
    pub fn with_get_id(
        mut self,
        get_id: impl Fn(&R) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.get_id = Some(Arc::new(get_id));
        self
    }

    /// Sets the default [`RouteTransition`] for routes returning [`RouteTransition::Default`].
    #[inline]
    pub fn default_transition(mut self, transition: RouteTransition) -> Self {
        self.default_transition = transition;
        self
    }

    /// Configures a per-route [`RouteTransition`] selector across all tabs.
    pub fn transition_for(mut self, f: impl Fn(&R) -> RouteTransition + 'static) -> Self {
        self.transition_for = Some(Rc::new(f));
        self
    }

    /// Attaches versioned cold-restart [`crate::NavigationPath`] persistence.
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

    /// Enables interactive leading-edge swipe-back gestures on [`crate::Outlet`] with `config`.
    #[inline]
    pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
        self.edge_swipe = Some(config);
        self
    }

    /// Sets an explicit child layout shell (e.g. tab bar + [`crate::Outlet`] + [`crate::ModalHost`]).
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

            let mut tab_state = self.tab_state;
            if let Some(get_id) = self.get_id {
                tab_state.set_get_id(get_id);
            }
            if let Some(persist) = &self.path_persistence
                && let Some(bytes) = persist.storage.load(&persist.key)
            {
                let _ = tab_state.restore_navigation_path(
                    &bytes,
                    persist.schema_version,
                    persist.limits,
                );
            }
            for g in self.guards {
                tab_state.add_guard(BoxedGuard(g));
            }
            let has_history = self.history_builder.is_some();
            let restored_tab_raw = active_tab_index.peek();
            let initial_forbidden = RefCell::new(None);
            let tab_state_sig: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>> =
                use_local_from(route_uri, |restored_uri| {
                    let hydrated_uri = (!restored_uri.is_empty()).then_some(restored_uri);
                    let hydrated_tab =
                        (restored_tab_raw != u32::MAX).then_some(restored_tab_raw as usize);

                    let mut tab_switch_blocked = false;
                    if let Some(idx) = hydrated_tab
                        && idx != tab_state.active_tab_index()
                        && idx < tab_state.tab_count()
                    {
                        match tab_state.switch_tab_by_index(idx) {
                            Ok(_) => {}
                            Err(crate::stack::NavigationError::Forbidden) => {
                                tab_switch_blocked = true;
                                if let Some(entry) = tab_state.tab_current_entry(idx) {
                                    *initial_forbidden.borrow_mut() = Some(entry.route.clone());
                                }
                            }
                            Err(_) => {
                                tab_switch_blocked = true;
                            }
                        }
                    }

                    if !tab_switch_blocked
                        && let Some(uri) = hydrated_uri
                        && let Some(restored) = R::parse_uri(uri)
                    {
                        if (!tab_state.guards().is_empty()
                            || &restored != tab_state.current_route())
                            && matches!(
                                tab_state.replace(restored.clone()),
                                Err(crate::stack::NavigationError::Forbidden)
                            )
                        {
                            *initial_forbidden.borrow_mut() = Some(restored);
                        }
                    } else if !has_history && !tab_state.guards().is_empty() {
                        let initial = tab_state.current_route().clone();
                        if matches!(
                            tab_state.replace(initial.clone()),
                            Err(crate::stack::NavigationError::Forbidden)
                        ) {
                            *initial_forbidden.borrow_mut() = Some(initial);
                        }
                    }

                    Rc::new(RefCell::new(tab_state))
                });

            let shared_tab = tab_state_sig.with_untracked(Rc::clone);
            let (driver, history_forbidden): (SharedDriver<R>, Option<R>) =
                match self.history_builder {
                    Some(build) => build(
                        shared_tab.clone(),
                        route_uri.peek_view(|uri| !uri.is_empty()) || restored_tab_raw != u32::MAX,
                    ),
                    None => (
                        Rc::new(RefCell::new(SharedTabDriver::<_, _, crate::MemoryHistoryBackend>(
                            shared_tab.clone(),
                            None,
                        ))),
                        None,
                    ),
                };
            active_tab_index.set(shared_tab.borrow().active_tab_index() as u32);
            let driver_sig = LocalSignal::new_in_scope(router_scope, driver.clone());

            let links = self.deep_links.config.clone();
            let forbidden = history_forbidden.or_else(|| initial_forbidden.into_inner());
            let nav = Navigator::provide_in_scope(
                router_scope,
                driver_sig,
                route_uri,
                links,
                Some(active_tab_index),
                forbidden,
            );
            if let Some(hook) = self.history_hook {
                hook(router_scope, nav, &driver);
            }
            let reselect = TabReselectContext::new();
            nav.set_tab_reselect(reselect.clone());
            provide_context_in_scope(router_scope, reselect.clone());
            let tab_nav = TabNavigator {
                nav,
                state: tab_state_sig,
                active_tab_index,
                reselect: LocalSignal::new_in_scope(router_scope, reselect),
            };
            provide_context_in_scope(router_scope, tab_nav);
            self.deep_links.install(move |route| {
                let _ = tab_nav.apply_deep_link(route);
            });

            let dispose = self.on_dispose;
            on_cleanup(move || {
                driver.borrow_mut().teardown();
                if let Some(cb) = dispose {
                    cb();
                }
            });

            #[cfg(feature = "devtools")]
            if let Some(deeplink_cfg) = self.devtools_attach {
                let shared_driver = driver_sig.with_untracked(Rc::clone);
                attach_global_devtools_plugin(
                    router_scope,
                    shared_driver,
                    deeplink_cfg,
                    move || {
                        tab_nav.notify_external_sync();
                    },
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
