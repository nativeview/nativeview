#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Cancel-on-drop one-shot [`sleep_ms`] future shared by every NVE crate (UI delays, query retry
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
