//! Declarative `nativeview-view` router provider components: [`RouterProvider`] and [`Tabs`].

mod provider;
mod tabs;

use nativeview_reactive::ScopeId;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use crate::route::Routable;

use super::{Navigator, SharedDriver};

pub use provider::RouterProvider;
pub use tabs::Tabs;

pub(super) type HistoryHook<R> = Box<dyn FnOnce(ScopeId, Navigator<R>, &SharedDriver<R>)>;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub(super) fn attach_history<R: Routable>(
    scope: ScopeId,
    nav: Navigator<R>,
    driver: &SharedDriver<R>,
) {
    super::mount::keep_scroll_in_session(nav.scroll());
    let (pending, waker) = super::mount::install_popstate_drain_hook(scope, nav);
    if let Some(backend) = driver.borrow_mut().history_backend()
        && let Err(err) = backend.listen(Box::new(move || {
            pending.set(true);
            waker.wake();
        }))
    {
        web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&err.to_string()));
    }
}

/// Both navigator kinds build one subtree with the same screen and modal policies.
macro_rules! provider_builders {
    () => {
        deep_link_builders!();
        screen_builders!(subtree);
        prefetch_builders!();

        /// Configures the modal overlay renderer consumed by [`crate::ModalHost`].
        pub fn with_modal<MV: View + 'static>(
            mut self,
            render_modal: impl Fn(&R) -> MV + 'static,
        ) -> Self {
            self.subtree.render_modal = Some(RouteRenderer::new(render_modal));
            self
        }

        /// Configures a 403 Forbidden fallback view rendered inside [`crate::Outlet`] whenever a guard
        /// denies navigation with [`GuardDecision::Forbidden`].
        pub fn on_forbidden<FV: View + 'static>(
            mut self,
            render_forbidden: impl Fn(&R) -> FV + 'static,
        ) -> Self {
            self.subtree.render_forbidden = Some(RouteRenderer::new(render_forbidden));
            self
        }

        /// Registers an additional cleanup callback invoked when this navigator scope disposes.
        pub fn on_dispose(mut self, f: impl FnOnce() + 'static) -> Self {
            self.on_dispose = Some(Box::new(f));
            self
        }

        /// Calls `f` after the browser went to another entry by itself (Back, Forward, an address
        /// typed by hand, a click on a `#part` link) and the app followed, with the entry, the
        /// direction and the distance.
        /// Navigation from the app itself is not reported, nor is one that a guard refused.
        pub fn on_history_arrival(
            mut self,
            f: impl Fn(&crate::HistoryArrival<R>) + 'static,
        ) -> Self {
            self.subtree.on_history_arrival = Some(Rc::new(f));
            self
        }

        /// Configures how inactive route entries are retained (`Unmount`, `KeepStack`, or `KeepTabs`).
        #[inline]
        pub fn retention(mut self, policy: RetentionPolicy) -> Self {
            self.subtree.retention = policy;
            self
        }

        /// Enables or disables automatic system Back interception (`GoBack` / Android Predictive Back
        /// `SceneFact::BackHandler` synced with `can_pop_sync`). Enabled (`true`) by default.
        #[inline]
        pub fn system_back(mut self, enabled: bool) -> Self {
            self.subtree.system_back = enabled;
            self
        }

        /// Enables interactive leading-edge swipe-back gestures on [`crate::Outlet`] with `config`.
        #[inline]
        pub fn with_edge_swipe_back(mut self, config: EdgeSwipeConfig) -> Self {
            self.subtree.edge_swipe = Some(config);
            self
        }

        /// Sets an explicit child layout shell (containing [`crate::Outlet`] / [`crate::ModalHost`]).
        pub fn child<CV: View + 'static>(mut self, child: CV) -> Self {
            self.subtree.child = Some(AnyView::new(child));
            self
        }

        /// Registers the runtime `"nv.router"` DevTools plugin automatically while this navigator is
        /// mounted (`devtools` feature).
        #[cfg(feature = "devtools")]
        pub fn with_devtools(mut self) -> Self {
            self.devtools_attach = Some(None);
            self
        }

        /// Registers the runtime `"nv.router"` DevTools plugin with `config` for `test_deeplink`
        /// inspection while this navigator is mounted (`devtools` feature).
        #[cfg(feature = "devtools")]
        pub fn with_devtools_deeplink(mut self, config: DeepLinkConfig) -> Self {
            self.devtools_attach = Some(Some(config));
            self
        }
    };
}
pub(super) use provider_builders;
