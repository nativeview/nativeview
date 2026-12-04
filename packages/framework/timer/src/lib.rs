#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Cancel-on-drop one-shot [`sleep_ms`] future shared by every NV crate (UI delays, query retry
//! backoff): one lazily spawned timer thread for all pending sleeps on native targets (no async
//! runtime dependency) and `setTimeout` / `clearTimeout` on `wasm32`. Executor-agnostic: it only
//! wakes the `Waker` it was polled with.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as imp;

#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
use wasm as imp;

/// Future completing `ms` milliseconds after its first poll (native: after creation); dropping
/// it early cancels the underlying timer.
#[must_use = "a Sleep does nothing unless awaited"]
pub struct Sleep(imp::Sleep);

impl Future for Sleep {
    type Output = ();

    #[inline]
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.0).poll(cx)
    }
}

/// Sleeps for `ms` milliseconds; `0` completes on the first poll.
#[inline]
pub fn sleep_ms(ms: u32) -> Sleep {
    Sleep(imp::Sleep::new(ms))
}

/// Boxed sleep future (`Send` on native, single-threaded on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type BoxedSleepFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Boxed sleep future (`Send` on native, single-threaded on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type BoxedSleepFuture = Pin<Box<dyn Future<Output = ()>>>;

/// Reference-counted boxed sleep callback (`Arc` on native, `Rc` on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type DefaultSleepCallback = std::sync::Arc<dyn Fn(u32) -> BoxedSleepFuture + Send + Sync>;

/// Reference-counted boxed sleep callback (`Arc` on native, `Rc` on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type DefaultSleepCallback = std::rc::Rc<dyn Fn(u32) -> BoxedSleepFuture>;

/// Returns the default platform boxed sleep callback (`Arc` on native, `Rc` on `wasm32`) backed by
/// cancel-on-drop [`sleep_ms`].
#[cfg(not(target_arch = "wasm32"))]
pub fn default_sleep_callback() -> DefaultSleepCallback {
    std::sync::Arc::new(|ms: u32| Box::pin(sleep_ms(ms)))
}

/// Returns the default platform boxed sleep callback (`Rc` on `wasm32`) backed by cancel-on-drop
/// [`sleep_ms`].
#[cfg(target_arch = "wasm32")]
pub fn default_sleep_callback() -> DefaultSleepCallback {
    std::rc::Rc::new(|ms: u32| Box::pin(sleep_ms(ms)))
}
