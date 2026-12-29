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
