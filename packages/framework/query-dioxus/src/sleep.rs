//! Retry-backoff sleep abstraction (`SleepCallback`) defaulting to the shared [`nativeview_timer`]
//! one-shot timer, with injectable deterministic test hooks.

use nativeview_query::Shared;
use nativeview_rpc::BoxFuture;

/// Async sleep callback used by [`crate::QueryClientProvider`] for exponential retry backoff.
#[cfg(not(target_arch = "wasm32"))]
pub type SleepCallback = Shared<dyn Fn(u32) -> BoxFuture<'static, ()> + Send + Sync>;

/// Async sleep callback used by [`crate::QueryClientProvider`] for exponential retry backoff.
#[cfg(target_arch = "wasm32")]
pub type SleepCallback = Shared<dyn Fn(u32) -> BoxFuture<'static, ()>>;

/// Cloneable, pointer-comparable handle wrapping a [`SleepCallback`] for use in Dioxus
/// `#[component]` props (e.g. [`crate::QueryClientProvider`]).
#[derive(Clone)]
pub struct SleepHandle(pub SleepCallback);

impl SleepHandle {
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn new(f: impl Fn(u32) -> BoxFuture<'static, ()> + Send + Sync + 'static) -> Self {
        Self(Shared::new(f))
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn new(f: impl Fn(u32) -> BoxFuture<'static, ()> + 'static) -> Self {
        Self(Shared::new(f))
    }

    #[inline]
    pub fn sleep_ms(&self, ms: u32) -> BoxFuture<'static, ()> {
        (self.0)(ms)
    }
}

impl PartialEq for SleepHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SleepHandle {}

/// Returns the default platform [`SleepCallback`]: the shared cancel-on-drop
/// [`nativeview_timer::sleep_ms`] (one timer thread on native, `setTimeout` on `wasm32`).
pub fn default_sleep_callback() -> SleepCallback {
    Shared::new(|ms: u32| -> BoxFuture<'static, ()> { Box::pin(nativeview_timer::sleep_ms(ms)) })
}
