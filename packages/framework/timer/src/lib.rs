//! Cancel-on-drop, executor-agnostic one-shot sleep timers shared across Native View Engine.
//!
//! `nativeview-timer` provides [`sleep_ms`] and [`Sleep`] for UI hover delays, tooltip timers,
//! query retry backoffs, and debouncing without pulling in Tokio or any async runtime.
//! Re-exported from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate as
//! `nativeview::timer`.
//!
//! **Rust-only crate:** `nativeview-timer` is an executor-agnostic Rust `Future` sleep utility
//! shared internally by Rust UI and query crates. Foreign languages do not ship bindings for it
//! because each language provides native async sleep (`Task.sleep` in Swift, `delay` in Kotlin,
//! `Future.delayed` in Dart, `std::this_thread::sleep_for` in C++, `setTimeout` in TypeScript);
//! see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
//!
//! Add `nativeview-timer` directly or enable `ui` / `query` on `nativeview`:
//!
//! ```toml
//! [dependencies]
//! nativeview-timer = "0.1"
//! ```
//!
//! Create and poll a cancel-on-drop [`Sleep`] future from any async executor (or drop it early to
//! cancel the underlying timer):
//!
//! ```rust
//! use core::future::Future;
//! use core::pin::pin;
//! use core::task::{Context, Poll, Waker};
//! use nativeview_timer::sleep_ms;
//!
//! // Zero-millisecond sleeps complete immediately on the first poll.
//! let mut immediate = pin!(sleep_ms(0));
//! let waker = Waker::noop();
//! let mut cx = Context::from_waker(&waker);
//! assert_eq!(immediate.as_mut().poll(&mut cx), Poll::Ready(()));
//!
//! // Dropping a pending sleep cancels its timer immediately.
//! let pending = sleep_ms(10_000);
//! drop(pending);
//! ```
//!
//! ## Platform Backends & Architecture
//!
//! - **Executor-agnostic**: [`Sleep`] only wakes the `Waker` it was last polled with. Inside a
//!   `ReactiveSurface`, that waker requests a host frame on every target (Web, Skia, Apple,
//!   Android, GTK, Qt, Windows).
//! - **Native targets**: one lazily spawned background thread (`nativeview-timer`) services every
//!   pending sleep via a deadline-ordered map and `Condvar` — zero async runtime dependencies.
//!   A thread that installs its own clock with [`set_guest_clock_hook`] has its sleeps end in
//!   [`poll_guest_timers`] instead, so a test can move time forward without waiting.
//! - **`wasm32` (`web-dom` feature, default)**: delegates to global `setTimeout` / `clearTimeout`
//!   (works in both `Window` and Web Worker scopes, chunking delays beyond `i32::MAX` ms).
//! - **`wasm32` (`--no-default-features`)**: uses a zero-dependency guest deadline wheel driven by
//!   [`poll_guest_timers`] and [`set_guest_timer_wake_hook`].
//! - **Cancel-on-drop**: dropping an incomplete [`Sleep`] immediately unschedules it.
//!
//! ## Key APIs
//!
//! - [`sleep_ms`] — create a cancel-on-drop [`Sleep`] future for a millisecond delay.
//! - [`Sleep`] — `Future<Output = ()>` representing a scheduled one-shot timer.
//! - [`default_sleep_callback`] — returns a platform-appropriate [`DefaultSleepCallback`] factory
//!   returning [`BoxedSleepFuture`] for dependency-injected schedulers and retry loops.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

mod guest;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native as imp;

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
mod wasm;
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
use wasm as imp;

#[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
use guest as imp;

pub use guest::{
    clear_guest_clock_hook, clear_guest_timer_wake_hook, guest_clock_ms,
    next_guest_timer_delay_ms, poll_guest_timers, set_guest_clock_hook, set_guest_timer_wake_hook,
};

/// Cancel-on-drop one-shot sleep future created by [`sleep_ms`].
///
/// Completes `ms` milliseconds after creation on native targets and non-browser `wasm32` guests
/// (or after its first poll on browser `wasm32` with `web-dom`). Dropping a pending `Sleep`
/// immediately cancels the underlying timer and frees its entry.
///
/// # Examples
///
/// ```rust
/// use core::future::Future;
/// use core::pin::pin;
/// use core::task::{Context, Poll, Waker};
/// use nativeview_timer::sleep_ms;
///
/// let mut sleep = pin!(sleep_ms(0));
/// let mut cx = Context::from_waker(Waker::noop());
/// assert_eq!(sleep.as_mut().poll(&mut cx), Poll::Ready(()));
/// ```
#[must_use = "a Sleep does nothing unless awaited"]
pub struct Sleep(imp::Sleep);

impl Future for Sleep {
    type Output = ();

    #[inline]
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.0).poll(cx)
    }
}

/// Returns a cancel-on-drop [`Sleep`] future that completes after `ms` milliseconds.
///
/// Passing `0` produces a future that resolves immediately on its first poll without touching the
/// timer wheel or `setTimeout`.
///
/// # Examples
///
/// ```rust
/// use core::future::Future;
/// use core::pin::pin;
/// use core::task::{Context, Poll, Waker};
/// use nativeview_timer::sleep_ms;
///
/// let mut ready = pin!(sleep_ms(0));
/// let mut cx = Context::from_waker(Waker::noop());
/// assert_eq!(ready.as_mut().poll(&mut cx), Poll::Ready(()));
/// ```
#[inline]
pub fn sleep_ms(ms: u32) -> Sleep {
    Sleep(imp::Sleep::new(ms))
}

/// Monotonic timestamp in milliseconds on every target: the [`set_guest_clock_hook`] clock when
/// one is installed, else `Instant` on native targets, `performance.now()` on browser `wasm32`,
/// and the host clock (`nv_host_clock_ms`) on non-browser `wasm32` guests.
///
/// Only differences between two readings are meaningful (the epoch is unspecified).
///
/// ```rust
/// let a = nativeview_timer::now_ms();
/// assert!(nativeview_timer::now_ms() >= a);
/// ```
pub fn now_ms() -> f64 {
    if let Some(clock) = guest::guest_clock_hook() {
        return clock() as f64;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::Instant;
        static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        wasm::performance_now()
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
    {
        guest_clock_ms() as f64
    }
}

/// Milliseconds since 1970-01-01 UTC by the clock of the device, on every target: the system time on native targets,
/// `Date.now()` on browser `wasm32`, and the wall clock of the host on non-browser `wasm32` guests.
///
/// People and the network set this clock, so it can jump. Measure how long something takes with [`now_ms`].
///
/// ```rust
/// assert!(nativeview_timer::epoch_ms() > 1_700_000_000_000);
/// ```
pub fn epoch_ms() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        i64::try_from(nativeview_abi::now_epoch_ms()).unwrap_or(i64::MAX)
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
    {
        let ms = nativeview_abi::wasm_host_clock_ms(nativeview_abi::NV_HOST_CLOCK_WALL_UTC);
        i64::try_from(ms).unwrap_or(i64::MAX)
    }
}

/// Boxed sleep future (`Send` on native targets, single-threaded on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type BoxedSleepFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Boxed sleep future (`Send` on native targets, single-threaded on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type BoxedSleepFuture = Pin<Box<dyn Future<Output = ()>>>;

/// Reference-counted boxed sleep factory (`Arc` on native targets, `Rc` on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type DefaultSleepCallback = std::sync::Arc<dyn Fn(u32) -> BoxedSleepFuture + Send + Sync>;

/// Reference-counted boxed sleep factory (`Arc` on native targets, `Rc` on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type DefaultSleepCallback = std::rc::Rc<dyn Fn(u32) -> BoxedSleepFuture>;

/// Returns the default platform boxed sleep factory backed by cancel-on-drop [`sleep_ms`].
///
/// On native targets this returns an `Arc<dyn Fn(u32) -> BoxedSleepFuture + Send + Sync>`; on
/// `wasm32` it returns an `Rc<dyn Fn(u32) -> BoxedSleepFuture>`.
///
/// # Examples
///
/// ```rust
/// use core::future::Future;
/// use core::task::{Context, Poll, Waker};
/// use nativeview_timer::default_sleep_callback;
///
/// let sleep_fn = default_sleep_callback();
/// let mut fut = sleep_fn(0);
/// let mut cx = Context::from_waker(Waker::noop());
/// assert_eq!(fut.as_mut().poll(&mut cx), Poll::Ready(()));
/// ```
#[cfg(not(target_arch = "wasm32"))]
pub fn default_sleep_callback() -> DefaultSleepCallback {
    std::sync::Arc::new(|ms: u32| Box::pin(sleep_ms(ms)))
}

/// Returns the default platform boxed sleep factory (`Rc` on `wasm32`) backed by cancel-on-drop
/// [`sleep_ms`].
#[cfg(target_arch = "wasm32")]
pub fn default_sleep_callback() -> DefaultSleepCallback {
    std::rc::Rc::new(|ms: u32| Box::pin(sleep_ms(ms)))
}
