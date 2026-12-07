//! Target-adaptive retry-backoff sleep abstraction ([`SleepCallback`], [`SleepHandle`]).

use nativeview_rpc::BoxFuture;

use crate::Shared;

/// Async sleep callback used by reactive query providers for exponential retry backoff.
#[cfg(not(target_arch = "wasm32"))]
pub type SleepCallback = Shared<dyn Fn(u32) -> BoxFuture<'static, ()> + Send + Sync>;

/// Async sleep callback used by reactive query providers for exponential retry backoff.
#[cfg(target_arch = "wasm32")]
pub type SleepCallback = Shared<dyn Fn(u32) -> BoxFuture<'static, ()>>;

/// Cloneable, pointer-comparable handle wrapping a [`SleepCallback`].
#[derive(Clone)]
pub struct SleepHandle(pub SleepCallback);

impl SleepHandle {
    /// Wraps a platform async sleep closure in a pointer-comparable [`SleepHandle`].
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn new(f: impl Fn(u32) -> BoxFuture<'static, ()> + Send + Sync + 'static) -> Self {
        Self(Shared::new(f))
    }

    /// Wraps a platform async sleep closure in a pointer-comparable [`SleepHandle`].
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub fn new(f: impl Fn(u32) -> BoxFuture<'static, ()> + 'static) -> Self {
        Self(Shared::new(f))
    }

    /// Returns a future that resolves after approximately `ms` milliseconds.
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
